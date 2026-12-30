//! Privacy cleaner: metadata inspection and lossless stripping.
//!
//! Inspection reads EXIF (via `kamadak-exif`, which handles JPEG/PNG/WebP/
//! HEIF containers), PNG text chunks, XMP presence, and MP4/MOV container
//! tags (via ffprobe). Stripping is lossless — image and sound data are
//! never re-encoded:
//!
//! * JPG: EXIF/XMP APP1, IPTC APP13 and COM segments are removed by
//!   rewriting the segment list; scan data stays byte-identical.
//! * PNG: `eXIf`/`tEXt`/`iTXt`/`zTXt` chunks are dropped; IDAT stays
//!   byte-identical.
//! * WebP: EXIF/XMP RIFF chunks are dropped (VP8X feature flags cleared);
//!   image chunks stay byte-identical.
//! * MP4/MOV/AVIF: container remux via the runtime FFmpeg
//!   (`-map_metadata -1 -c copy`), driven by the engine so cancellation and
//!   progress work uniformly — see [`remux_args`].
//! * HEIC: no lossless strip is available (FFmpeg has no HEIC muxer); a
//!   readable warning is returned instead, per the spec's
//!   warn-before-proceeding rule.

use crate::error::{Error, Result};
use crate::ffmpeg::FfmpegBin;
use std::io::BufReader;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

/// One piece of metadata found in a file.
#[derive(Debug, Clone, PartialEq)]
pub struct MetadataField {
    pub key: String,
    pub value: String,
    /// True when the field can identify a person, place or device.
    pub sensitive: bool,
}

/// Result of a strip operation.
#[derive(Debug, Default)]
pub struct StripReport {
    pub removed: Vec<String>,
    pub warnings: Vec<String>,
}

/// Inspect a file's metadata. `ffmpeg` is needed for MP4/MOV container tags.
pub fn inspect(input: &Path, ffmpeg: Option<&FfmpegBin>) -> Result<Vec<MetadataField>> {
    let ext = extension(input);
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "heic" | "heif" | "avif" => inspect_image(input, &ext),
        "mp4" | "mov" => {
            let bin = ffmpeg.ok_or(Error::FfmpegNotFound)?;
            inspect_container(input, bin)
        }
        other => Err(Error::Unsupported(format!(
            "metadata inspection is not supported for .{other} files"
        ))),
    }
}

/// Argument list for stripping container metadata by remuxing through
/// FFmpeg (streams are copied, never re-encoded). The engine runs these
/// args through its monitored spawner so cancellation and progress work.
pub fn remux_args(input: &Path, output: &Path) -> Vec<String> {
    vec![
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-map_metadata".into(),
        "-1".into(),
        "-c".into(),
        "copy".into(),
        "-fflags".into(),
        "+bitexact".into(),
        output.to_string_lossy().to_string(),
    ]
}

/// Strip metadata losslessly into `output` (never the input itself).
///
/// Handles the in-process formats (JPG, PNG, WebP). Container formats
/// (MP4/MOV/AVIF) go through the engine's remux path ([`remux_args`]);
/// HEIC returns a readable warning without touching the file. Cancellation
/// is checked between units of work.
pub fn strip(input: &Path, output: &Path, cancel: &AtomicBool) -> Result<StripReport> {
    if input == output {
        return Err(Error::InvalidInput(
            "refusing to overwrite the input file".to_string(),
        ));
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(Error::Cancelled);
    }
    let ext = extension(input);
    let report = match ext.as_str() {
        "jpg" | "jpeg" => {
            let data = std::fs::read(input)?;
            let (stripped, removed) = strip_jpeg(&data)?;
            std::fs::write(output, stripped)?;
            StripReport {
                removed,
                warnings: Vec::new(),
            }
        }
        "png" => {
            let data = std::fs::read(input)?;
            let (stripped, removed) = strip_png(&data)?;
            std::fs::write(output, stripped)?;
            StripReport {
                removed,
                warnings: Vec::new(),
            }
        }
        "webp" => {
            let data = std::fs::read(input)?;
            let (stripped, removed) = strip_webp(&data)?;
            std::fs::write(output, stripped)?;
            StripReport {
                removed,
                warnings: Vec::new(),
            }
        }
        "heic" | "heif" => {
            return Err(Error::Unsupported(
                "Lossless metadata removal for HEIC is not supported yet (no HEIF muxer is \
                 available). The file was not modified; its metadata is still intact."
                    .to_string(),
            ))
        }
        "mp4" | "mov" | "avif" => {
            return Err(Error::Unsupported(
                "container formats are stripped through the engine's remux path".to_string(),
            ))
        }
        other => {
            return Err(Error::Unsupported(format!(
                "metadata stripping is not supported for .{other} files"
            )))
        }
    };
    if cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(output);
        return Err(Error::Cancelled);
    }
    Ok(report)
}

fn extension(input: &Path) -> String {
    input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
}

// ---------------------------------------------------------------------------
// Inspection
// ---------------------------------------------------------------------------

fn inspect_image(input: &Path, ext: &str) -> Result<Vec<MetadataField>> {
    let mut fields = Vec::new();
    let file = std::fs::File::open(input)?;
    let mut reader = BufReader::new(file);
    match exif::Reader::new().read_from_container(&mut reader) {
        Ok(exif) => {
            for field in exif.fields() {
                let key = field.tag.to_string();
                let raw = field.display_value().with_unit(&exif).to_string();
                // kamadak-exif wraps ASCII values in quotes; strip them for
                // display.
                let value = raw
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .unwrap_or(&raw)
                    .to_string();
                if value.is_empty() {
                    continue;
                }
                fields.push(MetadataField {
                    sensitive: is_sensitive_tag(&key),
                    key,
                    value,
                });
            }
        }
        Err(_) => {
            // No EXIF is normal; only report it for formats where we could
            // not even parse the container.
        }
    }

    let data = std::fs::read(input)?;
    match ext {
        "jpg" | "jpeg" => {
            if find_subslice(&data, b"http://ns.adobe.com/xap/1.0/").is_some() {
                fields.push(MetadataField {
                    key: "XMP".to_string(),
                    value: "XMP metadata packet present".to_string(),
                    sensitive: true,
                });
            }
        }
        "png" => fields.extend(png_text_fields(&data)?),
        "webp" => {
            if find_subslice(&data, b"XMP ").is_some() {
                fields.push(MetadataField {
                    key: "XMP".to_string(),
                    value: "XMP chunk present".to_string(),
                    sensitive: true,
                });
            }
        }
        "heic" | "heif" | "avif" => {
            if find_subslice(&data, b"application/rdf+xml").is_some() {
                fields.push(MetadataField {
                    key: "XMP".to_string(),
                    value: "XMP item present".to_string(),
                    sensitive: true,
                });
            }
        }
        _ => {}
    }
    Ok(fields)
}

/// Read PNG tEXt/iTXt/zTXt chunks into fields.
fn png_text_fields(data: &[u8]) -> Result<Vec<MetadataField>> {
    let mut fields = Vec::new();
    for chunk in PngChunks::new(data)? {
        let (kind, payload, _raw) = chunk?;
        match kind {
            b"tEXt" => {
                if let Some((keyword, text)) = split_null(payload) {
                    fields.push(MetadataField {
                        key: format!("PNG text: {}", String::from_utf8_lossy(keyword)),
                        value: String::from_utf8_lossy(text).to_string(),
                        sensitive: true,
                    });
                }
            }
            b"zTXt" => {
                if let Some((keyword, rest)) = split_null(payload) {
                    if rest.len() > 1 {
                        let text = inflate(&rest[1..]).unwrap_or_default();
                        fields.push(MetadataField {
                            key: format!("PNG text: {}", String::from_utf8_lossy(keyword)),
                            value: String::from_utf8_lossy(&text).to_string(),
                            sensitive: true,
                        });
                    }
                }
            }
            b"iTXt" => {
                if let Some((keyword, rest)) = split_null(payload) {
                    // keyword\0 flag(1) method(1) language\0 translated\0 text
                    if rest.len() >= 2 {
                        let compressed = rest[0] == 1;
                        let mut pos = 2;
                        while pos < rest.len() && rest[pos] != 0 {
                            pos += 1;
                        }
                        pos += 1; // language
                        while pos < rest.len() && rest[pos] != 0 {
                            pos += 1;
                        }
                        pos += 1; // translated keyword
                        if pos <= rest.len() {
                            let text = &rest[pos.min(rest.len())..];
                            let text = if compressed {
                                inflate(text).unwrap_or_default()
                            } else {
                                text.to_vec()
                            };
                            fields.push(MetadataField {
                                key: format!("PNG text: {}", String::from_utf8_lossy(keyword)),
                                value: String::from_utf8_lossy(&text).to_string(),
                                sensitive: true,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(fields)
}

fn inspect_container(input: &Path, bin: &FfmpegBin) -> Result<Vec<MetadataField>> {
    let output = Command::new(&bin.ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format_tags:stream_tags",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(input)
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut fields = Vec::new();
    for line in text.lines() {
        if let Some(tag) = line.strip_prefix("TAG:") {
            if let Some((key, value)) = tag.split_once('=') {
                fields.push(MetadataField {
                    sensitive: is_sensitive_container_key(key),
                    key: key.to_string(),
                    value: value.to_string(),
                });
            }
        }
    }
    Ok(fields)
}

fn is_sensitive_tag(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.contains("gps")
        || k.contains("datetime")
        || k.contains("date")
        || matches!(
            k.as_str(),
            "make"
                | "model"
                | "artist"
                | "copyright"
                | "hostcomputer"
                | "ownername"
                | "camer ownername"
                | "usercomment"
                | "imagedescription"
                | "xpauthor"
                | "xpcomment"
                | "xpkeywords"
                | "xpsubject"
                | "xptitle"
                | "software"
        ) || k.contains("serialnumber")
        || k.contains("bodyserial")
        || k.contains("lensserial")
}

fn is_sensitive_container_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.contains("location")
        || k.contains("creation_time")
        || k.contains("comment")
        || k.contains("description")
        || k.contains("artist")
        || k.contains("copyright")
        || k.contains("make")
        || k.contains("model")
        || k.contains("encoder")
}

// ---------------------------------------------------------------------------
// Lossless strippers
// ---------------------------------------------------------------------------

/// Remove EXIF/XMP APP1, IPTC APP13 and COM segments from a JPEG.
/// Scan data (SOS onward) is copied byte-identical.
pub fn strip_jpeg(data: &[u8]) -> Result<(Vec<u8>, Vec<String>)> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return Err(Error::Decode("not a JPEG file".to_string()));
    }
    let mut out = vec![0xFF, 0xD8];
    let mut removed = Vec::new();
    let mut pos = 2usize;
    loop {
        if pos + 2 > data.len() {
            return Err(Error::Decode("truncated JPEG".to_string()));
        }
        if data[pos] != 0xFF {
            return Err(Error::Decode("invalid JPEG marker stream".to_string()));
        }
        let marker = data[pos + 1];
        match marker {
            0xD8 => {
                // Stray SOI: copy and continue.
                out.extend_from_slice(&data[pos..pos + 2]);
                pos += 2;
            }
            0xD9 => {
                out.extend_from_slice(&data[pos..pos + 2]);
                break;
            }
            0xDA => {
                // SOS: copy the header, then the rest of the file verbatim
                // (entropy-coded data + EOI) — byte-identical image data.
                if pos + 4 > data.len() {
                    return Err(Error::Decode("truncated JPEG SOS".to_string()));
                }
                let len = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as usize;
                if len < 2 || pos + 2 + len > data.len() {
                    return Err(Error::Decode("truncated JPEG SOS".to_string()));
                }
                out.extend_from_slice(&data[pos..]);
                break;
            }
            0x01 | 0xD0..=0xD7 => {
                // Standalone markers without a length field.
                out.extend_from_slice(&data[pos..pos + 2]);
                pos += 2;
            }
            _ => {
                if pos + 4 > data.len() {
                    return Err(Error::Decode("truncated JPEG segment".to_string()));
                }
                let len = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as usize;
                if len < 2 || pos + 2 + len > data.len() {
                    return Err(Error::Decode("truncated JPEG segment".to_string()));
                }
                let payload = &data[pos + 4..pos + 2 + len];
                let drop = match marker {
                    0xE1 => {
                        payload.starts_with(b"Exif\0\0")
                            || payload.starts_with(b"http://ns.adobe.com/xap/1.0/\0")
                            || payload.starts_with(b"http://ns.adobe.com/xmp/extension/\0")
                    }
                    0xED => true, // APP13: IPTC / Photoshop image resource blocks
                    0xFE => true, // COM: comment
                    _ => false,
                };
                if drop {
                    let name = match marker {
                        0xE1 if payload.starts_with(b"Exif\0\0") => "EXIF (APP1)",
                        0xE1 => "XMP (APP1)",
                        0xED => "IPTC (APP13)",
                        _ => "comment (COM)",
                    };
                    removed.push(name.to_string());
                } else {
                    out.extend_from_slice(&data[pos..pos + 2 + len]);
                }
                pos += 2 + len;
            }
        }
    }
    Ok((out, removed))
}

/// Drop eXIf/tEXt/iTXt/zTXt chunks from a PNG. All other chunks —
/// including IDAT — are copied byte-identical (CRC included).
pub fn strip_png(data: &[u8]) -> Result<(Vec<u8>, Vec<String>)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !data.starts_with(SIGNATURE) {
        return Err(Error::Decode("not a PNG file".to_string()));
    }
    let mut out = SIGNATURE.to_vec();
    let mut removed = Vec::new();
    for chunk in PngChunks::new(data)? {
        let (kind, payload, raw) = chunk?;
        let drop = matches!(kind, b"eXIf" | b"tEXt" | b"iTXt" | b"zTXt");
        if drop {
            removed.push(format!("PNG chunk {}", String::from_utf8_lossy(kind)));
        } else {
            out.extend_from_slice(raw);
        }
        let _ = payload;
        if kind == b"IEND" {
            break;
        }
    }
    Ok((out, removed))
}

/// Drop EXIF/XMP chunks from a WebP RIFF container and clear the VP8X
/// feature flags. Image chunks are copied byte-identical.
pub fn strip_webp(data: &[u8]) -> Result<(Vec<u8>, Vec<String>)> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return Err(Error::Decode("not a WebP file".to_string()));
    }
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&[0u8; 4]); // size placeholder
    out.extend_from_slice(b"WEBP");
    let mut removed = Vec::new();
    let mut pos = 12usize;
    while pos + 8 <= data.len() {
        let fourcc = &data[pos..pos + 4];
        let size = u32::from_le_bytes([
            data[pos + 4],
            data[pos + 5],
            data[pos + 6],
            data[pos + 7],
        ]) as usize;
        let total = 8 + size + (size % 2); // chunks are padded to even sizes
        if pos + total > data.len() {
            return Err(Error::Decode("truncated WebP chunk".to_string()));
        }
        let chunk = &data[pos..pos + total];
        match fourcc {
            b"EXIF" => removed.push("WebP EXIF chunk".to_string()),
            b"XMP " => removed.push("WebP XMP chunk".to_string()),
            b"VP8X" if size >= 1 => {
                // Clear the EXIF (0x08) and XMP (0x04) feature flags.
                let mut modified = chunk.to_vec();
                modified[8] &= !(0x08 | 0x04);
                out.extend_from_slice(&modified);
            }
            _ => out.extend_from_slice(chunk),
        }
        pos += total;
    }
    let riff_size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff_size.to_le_bytes());
    Ok((out, removed))
}

// ---------------------------------------------------------------------------
// Small parsing helpers
// ---------------------------------------------------------------------------

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

fn split_null(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let pos = data.iter().position(|&b| b == 0)?;
    Some((&data[..pos], &data[pos + 1..]))
}

fn inflate(data: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut decoder = flate2::read::ZlibDecoder::new(data);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out)?;
    Ok(out)
}

/// Iterator over PNG chunks: yields (type, payload, raw chunk bytes).
struct PngChunks<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> PngChunks<'a> {
    fn new(data: &'a [u8]) -> Result<Self> {
        if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(Error::Decode("not a PNG file".to_string()));
        }
        Ok(PngChunks { data, pos: 8 })
    }
}

impl<'a> Iterator for PngChunks<'a> {
    /// Ok((type, payload, raw)) or Err on truncation; None at the end.
    type Item = Result<(&'a [u8], &'a [u8], &'a [u8])>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos + 8 > self.data.len() {
            return None;
        }
        let len = u32::from_be_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]) as usize;
        let total = 12 + len;
        if self.pos + total > self.data.len() {
            return Some(Err(Error::Decode("truncated PNG chunk".to_string())));
        }
        let kind = &self.data[self.pos + 4..self.pos + 8];
        let payload = &self.data[self.pos + 8..self.pos + 8 + len];
        let raw = &self.data[self.pos..self.pos + total];
        self.pos += total;
        Some(Ok((kind, payload, raw)))
    }
}
