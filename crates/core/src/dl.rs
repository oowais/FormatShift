//! Runtime download manager (issue #17).
//!
//! Downloads the pinned FFmpeg / realesrgan archives from their upstream
//! distributors — the same URLs the fetch scripts use (a drift test keeps
//! the constants in sync) — verifies SHA256 fail-closed, extracts the
//! needed members in-app (pure Rust), and stores them atomically in the
//! per-user runtime directory. The original distributors remain the
//! conveyors of the GPL binaries; the app downloads on the user's behalf,
//! like a browser would.

use crate::error::{Error, Result};
use crate::runtime::user_runtime_dir;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    SevenZ,
    TarXz,
    Zip,
    Raw,
}

/// One pinned file of a runtime component.
pub struct FilePin {
    pub url: &'static str,
    pub sha256: &'static str,
    pub kind: ArchiveKind,
    /// Basename to extract from the archive; None for `Raw` (stored as-is).
    pub member: Option<&'static str>,
    /// Destination relative to the runtime directory.
    pub dest: &'static str,
}

pub struct Component {
    pub name: &'static str,
    pub files: &'static [FilePin],
}

// -- Pinned constants (mirror binaries/fetch_binaries.*; drift-tested) --

#[cfg(windows)]
const GYAN_URL: &str =
    "https://www.gyan.dev/ffmpeg/builds/packages/ffmpeg-2026-12-24-git-2e805fa820-full_build.7z";
#[cfg(windows)]
const GYAN_SHA: &str = "1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08";
#[cfg(target_os = "linux")]
const BTBN_URL: &str = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-12-29-12-42/ffmpeg-N-131092-gd54a7f7220-linux64-gpl.tar.xz";
#[cfg(target_os = "linux")]
const BTBN_SHA: &str = "ff049ec81f3e142ef51dd0f7d3ee7d5ea1a98be3661f25cf4980dc0735963e2d";
#[cfg(target_os = "macos")]
const EVERMEET_FFMPEG_URL: &str = "https://evermeet.cx/ffmpeg/ffmpeg-9.1.7z";
#[cfg(target_os = "macos")]
const EVERMEET_FFMPEG_SHA: &str =
    "444c55d14be960e76a14c469228ba703fd9007b5e4cd1c90e03e8e88e0802877";
#[cfg(target_os = "macos")]
const EVERMEET_FFPROBE_URL: &str = "https://evermeet.cx/ffmpeg/ffprobe-9.1.7z";
#[cfg(target_os = "macos")]
const EVERMEET_FFPROBE_SHA: &str =
    "ae9529fb2b21438548b7011bee2c1e3bb90c500d688d5d20f0a38407249cac86";
#[cfg(windows)]
const ESRGAN_WIN_URL: &str = "https://github.com/xinntao/Real-ESRGAN-ncnn-vulkan/releases/download/v0.2.0/realesrgan-ncnn-vulkan-v0.2.0-windows.zip";
#[cfg(target_os = "linux")]
const ESRGAN_LINUX_URL: &str = "https://github.com/xinntao/Real-ESRGAN-ncnn-vulkan/releases/download/v0.2.0/realesrgan-ncnn-vulkan-v0.2.0-ubuntu.zip";
#[cfg(target_os = "macos")]
const ESRGAN_MAC_URL: &str = "https://github.com/xinntao/Real-ESRGAN-ncnn-vulkan/releases/download/v0.2.0/realesrgan-ncnn-vulkan-v0.2.0-macos.zip";
#[cfg(windows)]
const ESRGAN_WIN_SHA: &str = "1bbbdb12d470af80b035c773682e144c6c2f6ece9210832a289af0a48ce3fa9a";
#[cfg(target_os = "linux")]
const ESRGAN_LINUX_SHA: &str = "d0e8e1cf954f5cde11be4745dd912cc3774bef36f71c5b1cb8f74c4112b6e919";
#[cfg(target_os = "macos")]
const ESRGAN_MAC_SHA: &str = "f1cc31f13398126ddec25a186b9e50c7ab3e4f2bc011d0222331b43ce2037d3b";
const MODEL_PARAM_URL: &str =
    "https://huggingface.co/edgetools/realesrgan/resolve/main/realesrgan-x4plus.param";
const MODEL_BIN_URL: &str =
    "https://huggingface.co/edgetools/realesrgan/resolve/main/realesrgan-x4plus.bin";
const MODEL_PARAM_SHA: &str = "35330ececcea33b6c397a72548e788d5d53becee4734c50b7fada36e89f10a86";
const MODEL_BIN_SHA: &str = "713ee713b0353afaa27976f0563a64a5043bd70b9bd8936c2e26e25ebcdbcddf";

#[cfg(windows)]
pub const FFMPEG_FILES: &[FilePin] = &[
    FilePin {
        url: GYAN_URL,
        sha256: GYAN_SHA,
        kind: ArchiveKind::SevenZ,
        member: Some("ffmpeg.exe"),
        dest: "ffmpeg.exe",
    },
    FilePin {
        url: GYAN_URL,
        sha256: GYAN_SHA,
        kind: ArchiveKind::SevenZ,
        member: Some("ffprobe.exe"),
        dest: "ffprobe.exe",
    },
];

#[cfg(target_os = "linux")]
pub const FFMPEG_FILES: &[FilePin] = &[
    FilePin {
        url: BTBN_URL,
        sha256: BTBN_SHA,
        kind: ArchiveKind::TarXz,
        member: Some("ffmpeg"),
        dest: "ffmpeg",
    },
    FilePin {
        url: BTBN_URL,
        sha256: BTBN_SHA,
        kind: ArchiveKind::TarXz,
        member: Some("ffprobe"),
        dest: "ffprobe",
    },
];

#[cfg(target_os = "macos")]
pub const FFMPEG_FILES: &[FilePin] = &[
    FilePin {
        url: EVERMEET_FFMPEG_URL,
        sha256: EVERMEET_FFMPEG_SHA,
        kind: ArchiveKind::SevenZ,
        member: Some("ffmpeg"),
        dest: "ffmpeg",
    },
    FilePin {
        url: EVERMEET_FFPROBE_URL,
        sha256: EVERMEET_FFPROBE_SHA,
        kind: ArchiveKind::SevenZ,
        member: Some("ffprobe"),
        dest: "ffprobe",
    },
];

#[cfg(windows)]
pub const UPSCALER_FILES: &[FilePin] = &[
    FilePin {
        url: ESRGAN_WIN_URL,
        sha256: ESRGAN_WIN_SHA,
        kind: ArchiveKind::Zip,
        member: Some("realesrgan-ncnn-vulkan.exe"),
        dest: "realesrgan-ncnn-vulkan.exe",
    },
    FilePin {
        url: ESRGAN_WIN_URL,
        sha256: ESRGAN_WIN_SHA,
        kind: ArchiveKind::Zip,
        member: Some("vcomp140.dll"),
        dest: "vcomp140.dll",
    },
    FilePin {
        url: MODEL_PARAM_URL,
        sha256: MODEL_PARAM_SHA,
        kind: ArchiveKind::Raw,
        member: None,
        dest: "models/realesrgan-x4plus.param",
    },
    FilePin {
        url: MODEL_BIN_URL,
        sha256: MODEL_BIN_SHA,
        kind: ArchiveKind::Raw,
        member: None,
        dest: "models/realesrgan-x4plus.bin",
    },
];

#[cfg(target_os = "linux")]
pub const UPSCALER_FILES: &[FilePin] = &[
    FilePin {
        url: ESRGAN_LINUX_URL,
        sha256: ESRGAN_LINUX_SHA,
        kind: ArchiveKind::Zip,
        member: Some("realesrgan-ncnn-vulkan"),
        dest: "realesrgan-ncnn-vulkan",
    },
    FilePin {
        url: MODEL_PARAM_URL,
        sha256: MODEL_PARAM_SHA,
        kind: ArchiveKind::Raw,
        member: None,
        dest: "models/realesrgan-x4plus.param",
    },
    FilePin {
        url: MODEL_BIN_URL,
        sha256: MODEL_BIN_SHA,
        kind: ArchiveKind::Raw,
        member: None,
        dest: "models/realesrgan-x4plus.bin",
    },
];

#[cfg(target_os = "macos")]
pub const UPSCALER_FILES: &[FilePin] = &[
    FilePin {
        url: ESRGAN_MAC_URL,
        sha256: ESRGAN_MAC_SHA,
        kind: ArchiveKind::Zip,
        member: Some("realesrgan-ncnn-vulkan"),
        dest: "realesrgan-ncnn-vulkan",
    },
    FilePin {
        url: MODEL_PARAM_URL,
        sha256: MODEL_PARAM_SHA,
        kind: ArchiveKind::Raw,
        member: None,
        dest: "models/realesrgan-x4plus.param",
    },
    FilePin {
        url: MODEL_BIN_URL,
        sha256: MODEL_BIN_SHA,
        kind: ArchiveKind::Raw,
        member: None,
        dest: "models/realesrgan-x4plus.bin",
    },
];

pub fn ffmpeg_component() -> Component {
    Component {
        name: "ffmpeg",
        files: FFMPEG_FILES,
    }
}

pub fn upscaler_component() -> Component {
    Component {
        name: "upscaler",
        files: UPSCALER_FILES,
    }
}

/// Every destination file of the component already exists in the runtime dir.
pub fn component_installed(component: &Component) -> bool {
    let dir = user_runtime_dir();
    component.files.iter().all(|f| dir.join(f.dest).is_file())
}

/// Install the ring crypto provider for rustls once, for every HTTPS
/// user of this crate (runtime downloads and the updater). `ureq` is
/// built with `rustls-no-provider`, so without this each request fails
/// with "No CryptoProvider for Rustls". `default_provider` is
/// deprecated in rustls 0.23.48+ only because ring lacks post-quantum
/// algorithms — classical TLS is unaffected, and ring avoids the cmake
/// build requirement of aws-lc.
#[allow(deprecated)]
pub fn ensure_crypto_provider() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn part_path(dest: &Path) -> PathBuf {
    let mut os = dest.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

/// Stream `reader` into `dest` via a `.part` file + rename, verifying the
/// SHA256 fail-closed. Checks `cancel` between chunks; `on_progress`
/// receives (downloaded, total). Any failure removes the partial file.
pub fn download_from_reader(
    reader: &mut dyn Read,
    total: Option<u64>,
    dest: &Path,
    expected_sha256: &str,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(u64, Option<u64>),
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(Error::Io)?;
    }
    let part = part_path(dest);
    let result = (|| -> Result<()> {
        let mut file = std::fs::File::create(&part).map_err(Error::Io)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65536];
        let mut downloaded = 0u64;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::Cancelled);
            }
            let n = reader.read(&mut buf).map_err(Error::Io)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(Error::Io)?;
            hasher.update(&buf[..n]);
            downloaded += n as u64;
            on_progress(downloaded, total);
        }
        let actual = hex(&hasher.finalize());
        if actual != expected_sha256 {
            return Err(Error::ChecksumMismatch {
                file: dest.display().to_string(),
                expected: expected_sha256.to_string(),
                actual,
            });
        }
        drop(file);
        std::fs::rename(&part, dest).map_err(Error::Io)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// HTTPS GET of one pinned file into `dest` (atomic, SHA256-verified).
pub fn download_file(
    url: &str,
    expected_sha256: &str,
    dest: &Path,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(u64, Option<u64>),
) -> Result<()> {
    // Issue #32: enforce the documented HTTPS-only contract before any
    // network activity, matching the updater's fail-closed behavior.
    if !url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
    {
        return Err(Error::Download(format!("{url}: refusing non-HTTPS URL")));
    }
    ensure_crypto_provider();
    let response = ureq::get(url)
        .header("User-Agent", "FormatShift-runtime-download")
        .call()
        .map_err(|e| Error::Download(format!("{url}: {e}")))?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    let mut reader = response.into_body().into_reader();
    download_from_reader(
        &mut reader,
        total,
        dest,
        expected_sha256,
        cancel,
        on_progress,
    )
}

fn basename(name: &str) -> &str {
    // 92 = backslash; 7z entries may use either separator.
    name.rsplit(|c: char| c == '/' || c as u32 == 92)
        .next()
        .unwrap_or(name)
}

/// Extract one member (matched by basename) from an archive into `dest`.
///
/// Issue #22: extraction writes a sibling temp file and renames it into
/// place only when complete, so a failed or cancelled extraction never
/// leaves a partial file at the final destination (which
/// `component_installed` would trust on the next launch). A stale temp
/// file is removed at the start of the next attempt.
/// Issue #21: on Unix, ZIP/7z members get the archive's mode when
/// present (default 0o755) with the exec bits always set — archives
/// built on Windows can carry a non-executable mode like 0o644, which
/// would leave downloaded runtime binaries unspawnable. Tar unpack and
/// raw copy preserve modes themselves.
pub fn extract_member(
    archive: &Path,
    kind: ArchiveKind,
    member: &str,
    dest: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(Error::Io)?;
    }
    let file_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "extract".to_string());
    let temp = dest
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".{file_name}.part"));
    let _ = std::fs::remove_file(&temp);
    // Unix mode to apply after extraction; None = already preserved by
    // the copy/unpack itself.
    let mut mode: Option<u32> = None;
    let found = match kind {
        ArchiveKind::Raw => {
            std::fs::copy(archive, &temp).map_err(Error::Io)?;
            true
        }
        ArchiveKind::SevenZ => {
            let mut reader =
                sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
                    .map_err(|e| Error::Download(format!("open {}: {e}", archive.display())))?;
            let mut found = false;
            reader
                .for_each_entries(|entry, r| {
                    if cancel.load(Ordering::SeqCst) {
                        return Ok(false);
                    }
                    if entry.is_directory {
                        return Ok(true);
                    }
                    if basename(&entry.name) == member {
                        let mut buf = Vec::new();
                        r.read_to_end(&mut buf)?;
                        std::fs::write(&temp, &buf)?;
                        // 7-Zip stores the Unix mode in the high 16
                        // attribute bits, flagged by 0x8000.
                        mode = Some(
                            if entry.has_windows_attributes
                                && entry.windows_attributes & 0x8000 != 0
                            {
                                (entry.windows_attributes >> 16) & 0xFFFF
                            } else {
                                0o755
                            },
                        );
                        found = true;
                    }
                    Ok(true)
                })
                .map_err(|e| Error::Download(format!("extract {}: {e}", archive.display())))?;
            found
        }
        ArchiveKind::TarXz => {
            let file = std::fs::File::open(archive).map_err(Error::Io)?;
            let reader = lzma_rust2::XzReader::new(file, true);
            let mut tar = tar::Archive::new(reader);
            let mut found = false;
            for entry in tar.entries().map_err(Error::Io)? {
                if cancel.load(Ordering::SeqCst) {
                    return Err(Error::Cancelled);
                }
                let mut entry = entry.map_err(Error::Io)?;
                let name = entry
                    .path()
                    .map_err(Error::Io)?
                    .to_string_lossy()
                    .into_owned();
                if basename(&name) == member {
                    entry.unpack(&temp).map_err(Error::Io)?;
                    found = true;
                }
            }
            found
        }
        ArchiveKind::Zip => {
            let file = std::fs::File::open(archive).map_err(Error::Io)?;
            let mut zip = zip::ZipArchive::new(file)
                .map_err(|e| Error::Download(format!("open {}: {e}", archive.display())))?;
            let names: Vec<String> = zip
                .file_names()
                .map(|r| r.map(|c| c.into_owned()))
                .collect::<std::result::Result<_, _>>()
                .map_err(|e| Error::Download(format!("list {}: {e}", archive.display())))?;
            let mut found = false;
            for name in names {
                if cancel.load(Ordering::SeqCst) {
                    return Err(Error::Cancelled);
                }
                if basename(&name) == member {
                    let mut entry = zip
                        .by_name(&name)
                        .map_err(|e| Error::Download(format!("{e}")))?;
                    let mut buf = Vec::new();
                    entry.read_to_end(&mut buf).map_err(Error::Io)?;
                    std::fs::write(&temp, &buf).map_err(Error::Io)?;
                    mode = Some(entry.unix_mode().unwrap_or(0o755));
                    found = true;
                }
            }
            found
        }
    };
    if cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&temp);
        return Err(Error::Cancelled);
    }
    if !found {
        let _ = std::fs::remove_file(&temp);
        return Err(Error::Download(format!(
            "member '{member}' not found in {}",
            archive.display()
        )));
    }
    if let Some(mode) = mode {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Issue #21: always set the exec bits — archives built on
            // Windows can carry a non-executable mode (e.g. 0o644),
            // which would leave the runtime binary unspawnable.
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(mode | 0o111))
                .map_err(Error::Io)?;
        }
        #[cfg(not(unix))]
        let _ = mode;
    }
    std::fs::rename(&temp, dest).map_err(Error::Io)?;
    Ok(())
}

/// Download + extract + store one component into the user runtime directory.
/// No-op when already installed. `on_progress` receives 0..=1 overall.
pub fn install_component(
    component: &Component,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(f32),
) -> Result<()> {
    if component_installed(component) {
        on_progress(1.0);
        return Ok(());
    }
    let runtime_dir = user_runtime_dir();
    std::fs::create_dir_all(&runtime_dir).map_err(Error::Io)?;
    let temp = runtime_dir.join(".download");
    std::fs::create_dir_all(&temp).map_err(Error::Io)?;
    // Destination files created by this attempt, removed again on
    // failure (issue #22) so a half-installed component is never trusted.
    let mut created: Vec<PathBuf> = Vec::new();

    // Unique archive URLs, in order (several files can share one archive).
    let mut urls: Vec<(&str, &str)> = Vec::new();
    for f in component.files {
        if !urls.iter().any(|(u, _)| *u == f.url) {
            urls.push((f.url, f.sha256));
        }
    }

    let result = (|| -> Result<()> {
        let segments = urls.len() as f32;
        for (i, (url, sha)) in urls.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::Cancelled);
            }
            let archive_path = temp.join(format!("archive-{i}"));
            let segment = 1.0 / segments;
            download_file(url, sha, &archive_path, cancel, &|done, total| {
                let frac = total.map(|t| done as f32 / t as f32).unwrap_or(0.0);
                on_progress((i as f32 + frac) * segment);
            })?;
            for f in component.files.iter().filter(|f| f.url == *url) {
                let dest = runtime_dir.join(f.dest);
                let existed = dest.exists();
                match f.kind {
                    ArchiveKind::Raw => {
                        if let Some(parent) = dest.parent() {
                            std::fs::create_dir_all(parent).map_err(Error::Io)?;
                        }
                        std::fs::rename(&archive_path, &dest).map_err(Error::Io)?;
                    }
                    kind => {
                        extract_member(&archive_path, kind, f.member.unwrap_or(""), &dest, cancel)?;
                    }
                }
                if !existed {
                    created.push(dest);
                }
            }
            let _ = std::fs::remove_file(&archive_path);
            on_progress((i + 1) as f32 * segment);
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&temp);
    if result.is_err() {
        // Issue #22: remove files created by this failed or cancelled
        // install so the next launch re-downloads cleanly instead of
        // trusting a half-installed component.
        for path in &created {
            let _ = std::fs::remove_file(path);
        }
    }
    result
}

/// Install the pinned FFmpeg runtime for this OS (consent handled by UI).
pub fn install_ffmpeg(cancel: &AtomicBool, on_progress: &dyn Fn(f32)) -> Result<()> {
    install_component(&ffmpeg_component(), cancel, on_progress)
}

/// Install the pinned upscaler runtime (binary + model weights) for this OS.
pub fn install_upscaler(cancel: &AtomicBool, on_progress: &dyn Fn(f32)) -> Result<()> {
    install_component(&upscaler_component(), cancel, on_progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn download_file_rejects_non_https() {
        let dir = temp_dir("https");
        let dest = dir.join("should-not-exist.bin");
        let cancel = AtomicBool::new(false);
        for url in [
            "http://example.com/runtime.zip",
            "ftp://example.com/runtime.zip",
            "example.com/runtime.zip",
        ] {
            let err = download_file(url, "abc123", &dest, &cancel, &|_, _| {}).unwrap_err();
            assert!(
                err.to_string().contains("non-HTTPS"),
                "unexpected error for {url}: {err}"
            );
        }
        assert!(!dest.exists(), "no request and no file for plain HTTP");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("formatshift-dl-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sha_of(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    #[test]
    fn download_success_verifies_and_renames() {
        let dir = temp_dir("ok");
        let dest = dir.join("file.bin");
        let data = b"hello runtime";
        let sha = sha_of(data);
        let cancel = AtomicBool::new(false);
        let mut cursor = Cursor::new(data.to_vec());
        download_from_reader(
            &mut cursor,
            Some(data.len() as u64),
            &dest,
            &sha,
            &cancel,
            &|_, _| {},
        )
        .expect("download ok");
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part_path(&dest).exists());
    }

    #[test]
    fn checksum_mismatch_fails_closed() {
        let dir = temp_dir("bad");
        let dest = dir.join("file.bin");
        let cancel = AtomicBool::new(false);
        let mut cursor = Cursor::new(b"hello runtime".to_vec());
        let err = download_from_reader(&mut cursor, None, &dest, "00", &cancel, &|_, _| {})
            .expect_err("mismatch must fail");
        assert!(matches!(err, Error::ChecksumMismatch { .. }));
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }

    #[test]
    fn cancelled_download_removes_partial() {
        let dir = temp_dir("cancel");
        let dest = dir.join("file.bin");
        let cancel = AtomicBool::new(false);
        let data = vec![0u8; 200000]; // several chunks
        let sha = sha_of(&data);
        let mut cursor = Cursor::new(data);
        let err = download_from_reader(&mut cursor, None, &dest, &sha, &cancel, &|_, _| {
            cancel.store(true, Ordering::SeqCst); // cancel after the first chunk
        })
        .expect_err("cancelled");
        assert!(matches!(err, Error::Cancelled));
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }

    #[test]
    fn extract_sevenz_fixture() {
        let dir = temp_dir("7z");
        let dest = dir.join("ffmpeg.exe");
        let cancel = AtomicBool::new(false);
        extract_member(
            &fixture("runtime.7z"),
            ArchiveKind::SevenZ,
            "ffmpeg.exe",
            &dest,
            &cancel,
        )
        .expect("extract 7z");
        assert_eq!(
            std::fs::read_to_string(&dest)
                .unwrap()
                .replace("\r\n", "\n"),
            "fake ffmpeg binary fixture v1\n"
        );
    }

    #[test]
    fn extract_tarxz_fixture() {
        let dir = temp_dir("xz");
        let dest = dir.join("ffprobe");
        let cancel = AtomicBool::new(false);
        extract_member(
            &fixture("runtime.tar.xz"),
            ArchiveKind::TarXz,
            "ffprobe",
            &dest,
            &cancel,
        )
        .expect("extract tar.xz");
        assert_eq!(
            std::fs::read_to_string(&dest)
                .unwrap()
                .replace("\r\n", "\n"),
            "fake ffprobe binary fixture v1\n"
        );
    }

    #[test]
    fn extract_zip_fixture() {
        let dir = temp_dir("zip");
        let dest = dir.join("ffmpeg.exe");
        let cancel = AtomicBool::new(false);
        extract_member(
            &fixture("runtime.zip"),
            ArchiveKind::Zip,
            "ffmpeg.exe",
            &dest,
            &cancel,
        )
        .expect("extract zip");
        assert_eq!(
            std::fs::read_to_string(&dest)
                .unwrap()
                .replace("\r\n", "\n"),
            "fake ffmpeg binary fixture v1\n"
        );
    }

    #[test]
    fn missing_member_is_an_error() {
        let dir = temp_dir("missing");
        let dest = dir.join("nope");
        let cancel = AtomicBool::new(false);
        let err = extract_member(
            &fixture("runtime.zip"),
            ArchiveKind::Zip,
            "nope",
            &dest,
            &cancel,
        )
        .expect_err("missing member must fail");
        assert!(matches!(err, Error::Download(_)));
        // Issue #22: a failed extraction leaves no partial destination
        // and no temp file behind.
        assert!(!dest.exists(), "no partial dest on failure");
        assert!(!dir.join(".nope.part").exists(), "temp file cleaned up");
    }

    #[test]
    fn cancelled_extract_leaves_no_dest() {
        let dir = temp_dir("cancel-extract");
        let dest = dir.join("ffmpeg.exe");
        let cancel = AtomicBool::new(true);
        let err = extract_member(
            &fixture("runtime.zip"),
            ArchiveKind::Zip,
            "ffmpeg.exe",
            &dest,
            &cancel,
        )
        .expect_err("cancelled extraction must fail");
        assert!(matches!(err, Error::Cancelled));
        assert!(!dest.exists(), "cancelled extraction leaves no dest");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn successful_extract_leaves_no_temp_file() {
        let dir = temp_dir("tempfile");
        let dest = dir.join("ffmpeg.exe");
        let cancel = AtomicBool::new(false);
        extract_member(
            &fixture("runtime.zip"),
            ArchiveKind::Zip,
            "ffmpeg.exe",
            &dest,
            &cancel,
        )
        .expect("extract zip");
        assert!(dest.is_file());
        assert!(
            !dir.join(".ffmpeg.exe.part").exists(),
            "temp file renamed away"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn extract_zip_marks_member_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("execbit");
        let dest = dir.join("realesrgan-ncnn-vulkan");
        let cancel = AtomicBool::new(false);
        extract_member(
            &fixture("runtime.zip"),
            ArchiveKind::Zip,
            "ffmpeg.exe",
            &dest,
            &cancel,
        )
        .expect("extract zip");
        // Issue #21: the fixture carries a non-executable mode (built on
        // Windows), and the exec bits must still be set so the binary
        // stays spawnable.
        let mode = std::fs::metadata(&dest).unwrap().permissions().mode();
        assert!(mode & 0o111 != 0, "exec bit set, mode {mode:o}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Manual end-to-end check against the real upstream (network); run with
    /// `cargo test -p formatshift-core --lib dl::tests::real_download_e2e -- --ignored`.
    /// Downloads the small realesrgan zip (~2 MB), verifies its pinned
    /// SHA256 over real HTTPS, and extracts the binary member.
    #[test]
    #[ignore]
    fn real_download_e2e() {
        let dir = temp_dir("e2e");
        let pin = &UPSCALER_FILES[0]; // the realesrgan zip on every OS
        let archive = dir.join("upscaler.archive");
        let cancel = AtomicBool::new(false);
        download_file(pin.url, pin.sha256, &archive, &cancel, &|done, total| {
            eprintln!("downloaded {done} of {total:?} bytes");
        })
        .expect("real HTTPS download with pinned SHA256");
        let out = dir.join("upscaler-bin");
        extract_member(&archive, pin.kind, pin.member.unwrap_or(""), &out, &cancel)
            .expect("extract real archive");
        assert!(
            out.metadata().unwrap().len() > 1_000_000,
            "extracted binary suspiciously small"
        );
    }

    /// The pinned SHA256 constants must stay in sync with the fetch scripts
    /// (URLs are assembled from base+package variables there, so only the
    /// hashes appear verbatim).
    #[test]
    fn pin_hashes_match_fetch_scripts() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..");
        let mut script_text = String::new();
        for script in ["binaries/fetch_binaries.sh", "binaries/fetch_binaries.ps1"] {
            script_text
                .push_str(&std::fs::read_to_string(root.join(script)).expect("read fetch script"));
        }
        for file in FFMPEG_FILES.iter().chain(UPSCALER_FILES.iter()) {
            assert!(
                script_text.contains(file.sha256),
                "sha256 {} for {} not found in fetch scripts",
                file.sha256,
                file.url
            );
        }
    }
}
