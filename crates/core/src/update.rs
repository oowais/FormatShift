//! Update feed (appcast) support for the Windows updater (issue #12).
//!
//! The feed uses the standard Sparkle/WinSparkle appcast format: RSS 2.0
//! with the sparkle namespace. Update packages are authenticated with
//! Ed25519 signatures over the enclosure file bytes (`sparkle:edSignature`,
//! base64), the same scheme `winsparkle-tool sign/verify` produces — the
//! test vectors below are cross-validated against that official tool.
//! Verification is fail-closed: unsigned, tampered, corrupt or wrongly-keyed
//! packages are always rejected.

use crate::error::{Error, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use ed25519_dalek::{Signature, VerifyingKey};
use std::cmp::Ordering;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

/// The sparkle XML namespace used by Sparkle and WinSparkle appcasts.
pub const SPARKLE_NS: &str = "http://www.andymatuschak.org/xml-namespaces/sparkle";

/// Production appcast feed (issue #33: shared with the app model so the
/// live-feed test guards the same URL production uses). Served from the
/// fixed rolling `appcast` release that the Windows release workflow
/// overwrites on every tag — NOT from `releases/latest`, which 404s
/// whenever another workflow (AppImage) publishes a newer release
/// before the Windows one has uploaded its appcast.xml.
pub const APPCAST_URL: &str =
    "https://github.com/oowais/FormatShift/releases/download/appcast/appcast.xml";

/// Maximum accepted appcast size (4 MiB); larger responses are rejected.
const MAX_FEED_BYTES: u64 = 4 * 1024 * 1024;

/// One `<item>` of an appcast feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub title: String,
    /// `sparkle:version` — compared against the running app version.
    pub version: String,
    pub notes_url: Option<String>,
    pub pub_date: Option<String>,
    /// Enclosure `url` — the installer download.
    pub download_url: String,
    pub length: Option<u64>,
    /// Enclosure `sparkle:os` (e.g. "windows-x64"); None means any OS.
    pub os: Option<String>,
    /// Enclosure `sparkle:installerArguments`.
    pub installer_arguments: Option<String>,
    /// Enclosure `sparkle:edSignature` (base64 Ed25519 over the file bytes).
    pub ed_signature: Option<String>,
}

/// Fetches an appcast over HTTPS. Plain HTTP URLs are refused: an
/// intermediary could otherwise replace the feed and the download URL.
pub fn fetch_appcast(url: &str) -> Result<String> {
    crate::dl::ensure_crypto_provider();
    if !url.starts_with("https://") {
        return Err(Error::UpdateFeed(format!(
            "refusing non-HTTPS appcast URL: {url}"
        )));
    }
    let response = ureq::get(url)
        .header("User-Agent", "FormatShift-update-check")
        .call()
        .map_err(|e| Error::UpdateFeed(format!("{url}: {e}")))?;
    let mut xml = String::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_FEED_BYTES)
        .read_to_string(&mut xml)
        .map_err(|e| Error::UpdateFeed(format!("{url}: {e}")))?;
    Ok(xml)
}

/// Parses all `<item>` entries of an appcast. Items missing a version or an
/// enclosure URL are rejected — a feed entry that cannot be verified or
/// downloaded is a feed error, not a silently skipped update.
pub fn parse_appcast(xml: &str) -> Result<Vec<UpdateInfo>> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| Error::UpdateFeed(format!("invalid XML: {e}")))?;
    let mut items = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "item")
    {
        items.push(parse_item(&node)?);
    }
    Ok(items)
}

fn parse_item(node: &roxmltree::Node<'_, '_>) -> Result<UpdateInfo> {
    let mut title = String::new();
    let mut version = None;
    let mut notes_url = None;
    let mut pub_date = None;
    let mut enclosure = None;

    for child in node.children().filter(|n| n.is_element()) {
        let name = child.tag_name();
        match (name.namespace(), name.name()) {
            (None, "title") => title = child.text().unwrap_or_default().trim().to_string(),
            (Some(SPARKLE_NS), "version") => {
                version = Some(child.text().unwrap_or_default().trim().to_string())
            }
            (Some(SPARKLE_NS), "releaseNotesLink") => {
                notes_url = Some(child.text().unwrap_or_default().trim().to_string())
            }
            (None, "pubDate") => {
                pub_date = Some(child.text().unwrap_or_default().trim().to_string())
            }
            (None, "enclosure") => enclosure = Some(child),
            _ => {}
        }
    }

    let version = version
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::UpdateFeed("item missing sparkle:version".into()))?;
    let enc = enclosure.ok_or_else(|| Error::UpdateFeed("item missing enclosure".into()))?;
    let download_url = enc
        .attribute("url")
        .filter(|u| !u.is_empty())
        .ok_or_else(|| Error::UpdateFeed("enclosure missing url".into()))?
        .to_string();

    Ok(UpdateInfo {
        title,
        version,
        notes_url,
        pub_date,
        download_url,
        length: enc.attribute("length").and_then(|l| l.parse::<u64>().ok()),
        os: sparkle_attr(&enc, "os").map(str::to_string),
        installer_arguments: sparkle_attr(&enc, "installerArguments").map(str::to_string),
        ed_signature: sparkle_attr(&enc, "edSignature").map(str::to_string),
    })
}

fn sparkle_attr<'a>(node: &roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attribute((SPARKLE_NS, name))
}

/// Compares dotted version strings component by component. Numeric
/// components compare numerically ("1.10.0" > "1.9.9"); anything else
/// compares lexically. Missing components count as "0" ("1.2" == "1.2.0").
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let ac: Vec<&str> = a.split('.').collect();
    let bc: Vec<&str> = b.split('.').collect();
    for i in 0..ac.len().max(bc.len()) {
        let x = ac.get(i).copied().unwrap_or("0");
        let y = bc.get(i).copied().unwrap_or("0");
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(xn), Ok(yn)) => xn.cmp(&yn),
            _ => x.cmp(y),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    Ordering::Equal
}

/// True only when `candidate` is strictly newer than `current`; equal and
/// older versions (downgrade attempts) are rejected.
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    compare_versions(candidate, current) == Ordering::Greater
}

/// Picks the update to offer: the highest-version item that targets this
/// build (Windows x64: no `sparkle:os`, "windows" or "windows-x64") and is
/// strictly newer than `current_version`.
pub fn select_update<'a>(items: &'a [UpdateInfo], current_version: &str) -> Option<&'a UpdateInfo> {
    items
        .iter()
        .filter(|i| os_matches(i.os.as_deref()))
        .filter(|i| is_newer_version(&i.version, current_version))
        .max_by(|a, b| compare_versions(&a.version, &b.version))
}

fn os_matches(os: Option<&str>) -> bool {
    matches!(os, None | Some("windows") | Some("windows-x64"))
}

/// Validates a pinned public key: base64, exactly 32 bytes, and a
/// usable Ed25519 verifying key. Lets the app fail fast on a
/// misconfigured key instead of at first update.
pub fn validate_public_key(public_key_b64: &str) -> Result<VerifyingKey> {
    let invalid = || Error::UpdateSignatureInvalid;
    let pub_bytes = STANDARD
        .decode(public_key_b64.trim())
        .map_err(|_| invalid())?;
    let pub_bytes: [u8; 32] = pub_bytes.try_into().map_err(|_| invalid())?;
    VerifyingKey::from_bytes(&pub_bytes).map_err(|_| invalid())
}

/// Verifies an downloaded update package against the pinned public key.
///
/// Fail-closed: a missing signature, malformed base64, a wrong key, or any
/// mismatch returns an error — the package must never be installed.
pub fn verify_package(
    public_key_b64: &str,
    signature_b64: Option<&str>,
    file_bytes: &[u8],
) -> Result<()> {
    let signature_b64 = signature_b64.ok_or(Error::UpdateUnsigned)?;
    let invalid = || Error::UpdateSignatureInvalid;
    let key = validate_public_key(public_key_b64)?;
    let sig_bytes = STANDARD
        .decode(signature_b64.trim())
        .map_err(|_| invalid())?;
    let sig_bytes: [u8; 64] = sig_bytes.try_into().map_err(|_| invalid())?;
    let signature = Signature::from_bytes(&sig_bytes);
    key.verify_strict(file_bytes, &signature)
        .map_err(|_| invalid())
}

/// Downloads an update package into `dest_dir` and verifies its Ed25519
/// signature before it appears under its final name. Fail-closed:
/// non-HTTPS URLs, unsafe file names, cancellation, truncated downloads
/// and signature mismatches all return an error and remove the partial
/// file, so a rejected package can never look installed.
pub fn download_package(
    info: &UpdateInfo,
    public_key_b64: &str,
    dest_dir: &Path,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(f32),
) -> Result<PathBuf> {
    crate::dl::ensure_crypto_provider();
    if !info.download_url.starts_with("https://") {
        return Err(Error::UpdateFeed(format!(
            "refusing non-HTTPS download URL: {}",
            info.download_url
        )));
    }
    let name = info
        .download_url
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .ok_or_else(|| Error::UpdateFeed("enclosure URL has no file name".into()))?;
    // The name becomes a local path: allow only plain file characters so
    // a malicious feed cannot write outside `dest_dir`.
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(Error::UpdateFeed(format!(
            "unsafe enclosure file name: {name}"
        )));
    }

    std::fs::create_dir_all(dest_dir)?;
    let final_path = dest_dir.join(name);
    let part_path = dest_dir.join(format!("{name}.part"));
    let result = download_verified(
        info,
        public_key_b64,
        &part_path,
        &final_path,
        cancel,
        on_progress,
    );
    if result.is_err() {
        let _ = std::fs::remove_file(&part_path);
    }
    result
}

fn download_verified(
    info: &UpdateInfo,
    public_key_b64: &str,
    part_path: &Path,
    final_path: &Path,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(f32),
) -> Result<PathBuf> {
    let response = ureq::get(&info.download_url)
        .header("User-Agent", "FormatShift-update-download")
        .call()
        .map_err(|e| Error::Download(format!("{}: {e}", info.download_url)))?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .or(info.length);
    let mut reader = response.into_body().into_reader();
    let mut file = std::fs::File::create(part_path)?;
    let mut buf = [0u8; 65536];
    let mut received = 0u64;
    loop {
        if cancel.load(AtomicOrdering::SeqCst) {
            return Err(Error::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        received += n as u64;
        if let Some(t) = total.filter(|t| *t > 0) {
            on_progress((received as f32 / t as f32).min(1.0));
        }
    }
    drop(file);
    if let Some(t) = total {
        if received != t {
            return Err(Error::UpdateFeed(format!(
                "incomplete download: {received} of {t} bytes"
            )));
        }
    }
    let bytes = std::fs::read(part_path)?;
    verify_package(public_key_b64, info.ed_signature.as_deref(), &bytes)?;
    std::fs::rename(part_path, final_path)?;
    on_progress(1.0);
    Ok(final_path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test-only keypair generated with the official winsparkle-tool 0.9.4
    // (`generate-key`); the private key lives only on the dev machine and is
    // never committed. The signature below was produced by
    // `winsparkle-tool sign` over `test_payload()` and confirmed with
    // `winsparkle-tool verify`, so these vectors cross-validate the Rust
    // verification against the reference implementation.
    const TEST_PUB: &str = "fkfu3gRIzOow4VVTV74LGitf25Dbqi5QbQKW/WWHA8c=";
    const TEST_SIG: &str =
        "WlE2VZaUrOM9enrXiexvqbuXOL9U+NMYTEaegq1MP+E6IPBdQEx3FNomfAW2aka4wEZmEOdoNXbMGE+UZHPcBQ==";

    fn test_payload() -> Vec<u8> {
        let mut v = b"FormatShift test installer payload v1.2.3\n".to_vec();
        for _ in 0..4 {
            v.extend(0..=255u8);
        }
        v
    }

    fn feed(items: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:sparkle="{SPARKLE_NS}">
  <channel>
    <title>FormatShift appcast</title>
    {items}
  </channel>
</rss>"#
        )
    }

    fn item(version: &str, os: Option<&str>, signature: Option<&str>) -> String {
        let os_attr = os
            .map(|o| format!(r#" sparkle:os="{o}""#))
            .unwrap_or_default();
        let sig_attr = signature
            .map(|s| format!(r#" sparkle:edSignature="{s}""#))
            .unwrap_or_default();
        format!(
            r#"<item>
      <title>Version {version}</title>
      <sparkle:version>{version}</sparkle:version>
      <sparkle:releaseNotesLink>https://example.com/notes/{version}.html</sparkle:releaseNotesLink>
      <pubDate>Fri, 06 Feb 2026 22:49:00 +0100</pubDate>
      <enclosure url="https://example.com/FormatShift-{version}-Setup.exe" length="1066" type="application/octet-stream"{os_attr}{sig_attr} sparkle:installerArguments="/SILENT /SP-"/>
    </item>"#
        )
    }

    #[test]
    fn parses_feed_items_with_all_fields() {
        let xml = feed(&item("0.1.3", Some("windows-x64"), Some(TEST_SIG)));
        let items = parse_appcast(&xml).unwrap();
        assert_eq!(items.len(), 1);
        let i = &items[0];
        assert_eq!(i.title, "Version 0.1.3");
        assert_eq!(i.version, "0.1.3");
        assert_eq!(
            i.notes_url.as_deref(),
            Some("https://example.com/notes/0.1.3.html")
        );
        assert_eq!(
            i.download_url,
            "https://example.com/FormatShift-0.1.3-Setup.exe"
        );
        assert_eq!(i.length, Some(1066));
        assert_eq!(i.os.as_deref(), Some("windows-x64"));
        assert_eq!(i.installer_arguments.as_deref(), Some("/SILENT /SP-"));
        assert_eq!(i.ed_signature.as_deref(), Some(TEST_SIG));
    }

    #[test]
    fn rejects_malformed_xml() {
        assert!(matches!(
            parse_appcast("<rss><channel>"),
            Err(Error::UpdateFeed(_))
        ));
    }

    #[test]
    fn rejects_item_without_version() {
        let xml = feed(r#"<item><title>x</title><enclosure url="https://e.com/x.exe"/></item>"#);
        assert!(matches!(parse_appcast(&xml), Err(Error::UpdateFeed(_))));
    }

    #[test]
    fn rejects_enclosure_without_url() {
        let xml =
            feed(r#"<item><sparkle:version>1.0</sparkle:version><enclosure length="5"/></item>"#);
        assert!(matches!(parse_appcast(&xml), Err(Error::UpdateFeed(_))));
    }

    #[test]
    fn version_comparison_is_numeric_and_pad_tolerant() {
        assert!(is_newer_version("1.2.10", "1.2.9"));
        assert!(is_newer_version("1.10.0", "1.9.9"));
        assert!(is_newer_version("2.0", "1.9.9"));
        assert!(is_newer_version("1.2.1", "1.2"));
        assert!(!is_newer_version("1.2", "1.2.0"));
        assert!(!is_newer_version("1.2.0", "1.2"));
        assert!(!is_newer_version("1.2.0", "1.2.0"));
        assert!(!is_newer_version("1.1.9", "1.2.0"));
    }

    #[test]
    fn select_picks_highest_newer_windows_item() {
        let xml = feed(&format!(
            "{}\n{}\n{}",
            item("0.1.2", Some("windows-x64"), Some(TEST_SIG)),
            item("0.2.0", Some("macos"), Some(TEST_SIG)),
            item("0.1.3", Some("windows"), Some(TEST_SIG)),
        ));
        let items = parse_appcast(&xml).unwrap();
        let selected = select_update(&items, "0.1.2").unwrap();
        // The macOS 0.2.0 item must not be offered on Windows.
        assert_eq!(selected.version, "0.1.3");
    }

    #[test]
    fn select_rejects_equal_and_older_versions() {
        let xml = feed(&format!(
            "{}\n{}",
            item("0.1.2", None, Some(TEST_SIG)),
            item("0.1.1", None, Some(TEST_SIG)),
        ));
        let items = parse_appcast(&xml).unwrap();
        assert!(select_update(&items, "0.1.2").is_none());
        assert!(select_update(&items, "0.2.0").is_none());
    }

    #[test]
    fn select_skips_other_platforms() {
        let xml = feed(&item("9.9.9", Some("windows-arm64"), Some(TEST_SIG)));
        let items = parse_appcast(&xml).unwrap();
        assert!(select_update(&items, "0.1.2").is_none());
    }

    #[test]
    fn verifies_official_tool_vector() {
        verify_package(TEST_PUB, Some(TEST_SIG), &test_payload()).unwrap();
    }

    #[test]
    fn validates_public_keys() {
        assert!(validate_public_key(TEST_PUB).is_ok());
        assert!(matches!(
            validate_public_key("!!!not-base64!!!"),
            Err(Error::UpdateSignatureInvalid)
        ));
        // Valid base64 but wrong length.
        assert!(matches!(
            validate_public_key("AAAA"),
            Err(Error::UpdateSignatureInvalid)
        ));
    }

    #[test]
    fn rejects_tampered_payload() {
        let mut payload = test_payload();
        payload[100] ^= 0xff;
        assert!(matches!(
            verify_package(TEST_PUB, Some(TEST_SIG), &payload),
            Err(Error::UpdateSignatureInvalid)
        ));
    }

    #[test]
    fn rejects_tampered_signature() {
        // First character changed to a different valid base64 character.
        let tampered = format!("A{}", &TEST_SIG[1..]);
        assert!(matches!(
            verify_package(TEST_PUB, Some(&tampered), &test_payload()),
            Err(Error::UpdateSignatureInvalid)
        ));
    }

    #[test]
    fn rejects_wrong_public_key() {
        let wrong = format!("g{}", &TEST_PUB[1..]);
        assert!(matches!(
            verify_package(&wrong, Some(TEST_SIG), &test_payload()),
            Err(Error::UpdateSignatureInvalid)
        ));
    }

    #[test]
    fn rejects_unsigned_package() {
        assert!(matches!(
            verify_package(TEST_PUB, None, &test_payload()),
            Err(Error::UpdateUnsigned)
        ));
    }

    #[test]
    fn rejects_malformed_signature_encoding() {
        assert!(matches!(
            verify_package(TEST_PUB, Some("!!!not-base64!!!"), &test_payload()),
            Err(Error::UpdateSignatureInvalid)
        ));
        // Valid base64 but wrong length.
        assert!(matches!(
            verify_package(TEST_PUB, Some("AAAA"), &test_payload()),
            Err(Error::UpdateSignatureInvalid)
        ));
    }

    #[test]
    fn fetch_refuses_plain_http() {
        assert!(matches!(
            fetch_appcast("http://example.com/appcast.xml"),
            Err(Error::UpdateFeed(_))
        ));
    }

    #[test]
    fn updater_entries_install_the_tls_provider() {
        // Regression (found on the installed v0.1.3 app): the updater
        // called ureq without installing a rustls CryptoProvider, so
        // every request failed with "No CryptoProvider for Rustls".
        // Offline proof: the http:// URLs below are rejected right
        // after provider setup, and the process default must exist.
        let _ = fetch_appcast("http://example.com/appcast.xml");
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());

        let info = info_with_url("http://example.com/FormatShift-Setup.exe");
        let _ = download_package(
            &info,
            TEST_PUB,
            Path::new("unused"),
            &AtomicBool::new(false),
            &|_| {},
        );
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }

    /// Manual live check, never run in CI: proves the TLS setup and
    /// parsing work against the real published feed. Run with:
    /// cargo test -p formatshift-core live_feed -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_feed_fetch_parses() {
        let xml = fetch_appcast(APPCAST_URL).unwrap();
        let items = parse_appcast(&xml).unwrap();
        assert!(!items.is_empty());
        // Issue #33: guard the production rollout path — the enclosure
        // must be served from this project's release download host.
        assert!(
            items[0]
                .download_url
                .starts_with("https://github.com/oowais/FormatShift/releases/download/"),
            "unexpected enclosure URL: {}",
            items[0].download_url
        );
        println!("live feed offers version {}", items[0].version);
    }

    fn info_with_url(url: &str) -> UpdateInfo {
        UpdateInfo {
            title: "Version 9.9.9".into(),
            version: "9.9.9".into(),
            notes_url: None,
            pub_date: None,
            download_url: url.into(),
            length: None,
            os: None,
            installer_arguments: None,
            ed_signature: Some(TEST_SIG.into()),
        }
    }

    #[test]
    fn download_rejects_non_https_url() {
        let info = info_with_url("http://example.com/FormatShift-Setup.exe");
        assert!(matches!(
            download_package(
                &info,
                TEST_PUB,
                Path::new("unused"),
                &AtomicBool::new(false),
                &|_| {}
            ),
            Err(Error::UpdateFeed(_))
        ));
    }

    #[test]
    fn download_rejects_unsafe_or_missing_file_name() {
        // Backslash would be a path separator on Windows.
        let info = info_with_url("https://example.com/bad\\name.exe");
        assert!(matches!(
            download_package(
                &info,
                TEST_PUB,
                Path::new("unused"),
                &AtomicBool::new(false),
                &|_| {}
            ),
            Err(Error::UpdateFeed(_))
        ));
        // No file name at all.
        let info = info_with_url("https://example.com/");
        assert!(matches!(
            download_package(
                &info,
                TEST_PUB,
                Path::new("unused"),
                &AtomicBool::new(false),
                &|_| {}
            ),
            Err(Error::UpdateFeed(_))
        ));
    }
}
