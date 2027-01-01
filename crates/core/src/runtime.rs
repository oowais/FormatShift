//! FFmpeg runtime resolution (issue #17).
//!
//! Policy: the app never ships FFmpeg itself. Runtime sources, in order:
//!   1. an explicit override directory (`FORMATSHIFT_FFMPEG_DIR`, used by
//!      CI and power users), then the system `PATH`;
//!   2. the per-user runtime directory, where the app stores a pinned
//!      runtime it downloaded with the user's consent (download manager
//!      lands with the next #17 step).
//!
//! The old bundled-next-to-the-exe walk-up was removed. Every candidate is
//! capability-checked per tool before use (result cached per binary
//! version); when no candidate can serve a tool, `Error::RuntimeRequired`
//! says exactly what is missing so the UI can offer the pinned download.
//!
//! Capability notes, verified empirically against the pinned build on
//! 2026-12-30: HEIC/AVIF files demux through the `mov` demuxer (HEIF is
//! BMFF-based) and decode with the `hevc`/`av1` decoders — there is no
//! separate "heif" demuxer in the pinned build. Demuxer names in
//! `-demuxers` output may be comma-separated alias lists
//! ("mov,mp4,m4a,3gp,3g2,mj2"); every alias is stored.

use crate::error::{Error, Result};
use crate::ffmpeg::FfmpegBin;
use crate::types::{Options, OptionsExt, Tool};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Environment variable naming a directory containing ffmpeg + ffprobe.
pub const OVERRIDE_ENV: &str = "FORMATSHIFT_FFMPEG_DIR";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSource {
    Override,
    System,
    UserData,
}

#[derive(Debug, Clone)]
pub struct Runtime {
    pub bin: FfmpegBin,
    pub source: RuntimeSource,
}

/// One capability a tool needs from the FFmpeg build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    Demuxer(&'static str),
    Decoder(&'static str),
    Encoder(&'static str),
    Muxer(&'static str),
    Filter(&'static str),
}

impl Capability {
    fn describe(&self) -> String {
        match self {
            Capability::Demuxer(n) => format!("demuxer '{n}'"),
            Capability::Decoder(n) => format!("decoder '{n}'"),
            Capability::Encoder(n) => format!("encoder '{n}'"),
            Capability::Muxer(n) => format!("muxer '{n}'"),
            Capability::Filter(n) => format!("filter '{n}'"),
        }
    }
}

/// The demuxers/decoders/encoders/muxers/filters a build provides.
#[derive(Debug, Default)]
pub struct Caps {
    pub demuxers: HashSet<String>,
    pub decoders: HashSet<String>,
    pub encoders: HashSet<String>,
    pub muxers: HashSet<String>,
    pub filters: HashSet<String>,
}

impl Caps {
    fn has(&self, c: &Capability) -> bool {
        match c {
            Capability::Demuxer(n) => self.demuxers.contains(*n),
            Capability::Decoder(n) => self.decoders.contains(*n),
            Capability::Encoder(n) => self.encoders.contains(*n),
            Capability::Muxer(n) => self.muxers.contains(*n),
            Capability::Filter(n) => self.filters.contains(*n),
        }
    }

    fn missing(&self, required: &[Capability]) -> Vec<String> {
        required
            .iter()
            .filter(|c| !self.has(c))
            .map(|c| c.describe())
            .collect()
    }
}

/// Parse `ffmpeg -demuxers/-muxers/-decoders/-encoders/-filters` output.
/// Entry lines follow a dashed separator line; each entry is a flag token
/// (letters, '.' or '|', at most 6 chars) followed by the name. Names may
/// be comma-separated alias lists — every alias is stored.
fn parse_list(output: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut in_entries = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if !in_entries {
            if trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-') {
                in_entries = true;
            }
            continue;
        }
        let mut tokens = trimmed.split_whitespace();
        let (Some(flags), Some(name)) = (tokens.next(), tokens.next()) else {
            continue;
        };
        let is_flags = flags.len() <= 6
            && flags
                .chars()
                .all(|c| c.is_ascii_alphabetic() || c == '.' || c == '|');
        if !is_flags {
            continue;
        }
        for alias in name.split(',') {
            if !alias.is_empty() {
                names.insert(alias.to_string());
            }
        }
    }
    names
}

fn list_output(ffmpeg: &Path, what: &str) -> Result<String> {
    let output = crate::ffmpeg::hidden_command(ffmpeg)
        .args(["-hide_banner", what])
        .output()
        .map_err(Error::Io)?;
    if !output.status.success() {
        return Err(Error::FfmpegFailed(format!("ffmpeg {what} failed")));
    }
    // Lists go to stdout on current builds; include stderr so an older
    // build that prints there still parses.
    Ok(format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

/// Probe every capability list of one binary. Expensive (5 process
/// spawns); callers should go through `caps_for`, which caches.
pub fn probe_caps(ffmpeg: &Path) -> Result<Caps> {
    Ok(Caps {
        demuxers: parse_list(&list_output(ffmpeg, "-demuxers")?),
        muxers: parse_list(&list_output(ffmpeg, "-muxers")?),
        decoders: parse_list(&list_output(ffmpeg, "-decoders")?),
        encoders: parse_list(&list_output(ffmpeg, "-encoders")?),
        filters: parse_list(&list_output(ffmpeg, "-filters")?),
    })
}

fn version_string(ffmpeg: &Path) -> String {
    crate::ffmpeg::hidden_command(ffmpeg)
        .arg("-version")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .map(|l| l.to_string())
        })
        .unwrap_or_default()
}

/// Cached capabilities per (binary path, version).
type CapsCache = HashMap<(PathBuf, String), Arc<Caps>>;

fn caps_cache() -> &'static Mutex<CapsCache> {
    static CACHE: OnceLock<Mutex<CapsCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_recover<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Capabilities of one binary, cached per (path, version) so a replaced
/// binary is re-probed while repeat lookups are free.
pub fn caps_for(ffmpeg: &Path) -> Result<Arc<Caps>> {
    let key = (ffmpeg.to_path_buf(), version_string(ffmpeg));
    if let Some(c) = lock_recover(caps_cache()).get(&key) {
        return Ok(Arc::clone(c));
    }
    let caps = Arc::new(probe_caps(ffmpeg)?);
    lock_recover(caps_cache()).insert(key, Arc::clone(&caps));
    Ok(caps)
}

fn exe_in(dir: &Path, name: &str) -> PathBuf {
    if cfg!(windows) {
        dir.join(format!("{name}.exe"))
    } else {
        dir.join(name)
    }
}

/// ffmpeg + ffprobe in one directory, if both exist.
pub fn find_in_dir(dir: &Path) -> Option<FfmpegBin> {
    let ffmpeg = exe_in(dir, "ffmpeg");
    let ffprobe = exe_in(dir, "ffprobe");
    (ffmpeg.is_file() && ffprobe.is_file()).then_some(FfmpegBin { ffmpeg, ffprobe })
}

/// ffmpeg + ffprobe on the system `PATH`.
pub fn find_on_path() -> Option<FfmpegBin> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if let Some(bin) = find_in_dir(&dir) {
            return Some(bin);
        }
    }
    None
}

/// Per-user directory where a consented runtime download is stored.
/// Separate from the install directory so app updates never touch it.
pub fn user_runtime_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("FormatShift").join("runtime");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("FormatShift")
                .join("runtime");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("formatshift").join("runtime");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("formatshift")
                .join("runtime");
        }
    }
    std::env::temp_dir().join("formatshift-runtime")
}

fn candidates() -> Vec<(RuntimeSource, FfmpegBin)> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::var_os(OVERRIDE_ENV) {
        if let Some(bin) = find_in_dir(Path::new(&dir)) {
            out.push((RuntimeSource::Override, bin));
        }
    }
    if let Some(bin) = find_on_path() {
        out.push((RuntimeSource::System, bin));
    }
    if let Some(bin) = find_in_dir(&user_runtime_dir()) {
        out.push((RuntimeSource::UserData, bin));
    }
    out
}

fn resolve_impl(
    tool_id: &str,
    required: &[Capability],
    candidates: Vec<(RuntimeSource, FfmpegBin)>,
    caps_of: &dyn Fn(&Path) -> Result<Arc<Caps>>,
) -> Result<Runtime> {
    let mut problems: Vec<String> = Vec::new();
    for (source, bin) in &candidates {
        match caps_of(&bin.ffmpeg) {
            Ok(caps) => {
                let missing = caps.missing(required);
                if missing.is_empty() {
                    return Ok(Runtime {
                        bin: bin.clone(),
                        source: *source,
                    });
                }
                problems.push(format!(
                    "{} lacks {}",
                    bin.ffmpeg.display(),
                    missing.join(", ")
                ));
            }
            Err(e) => problems.push(format!("{} unreadable: {e}", bin.ffmpeg.display())),
        }
    }
    let reason = if candidates.is_empty() {
        "no FFmpeg found (looked on PATH and in the app data runtime folder)".to_string()
    } else {
        format!("no usable FFmpeg ({})", problems.join("; "))
    };
    Err(Error::RuntimeRequired {
        tool: tool_id.to_string(),
        reason,
    })
}

/// Resolve a runtime that can serve `tool`, checking capabilities.
pub fn resolve_for_tool(tool: &Tool) -> Result<Runtime> {
    resolve_impl(tool.id, &required_caps(tool), candidates(), &|p| {
        caps_for(p)
    })
}

/// Resolve any available runtime without capability checks. Used by tests
/// and by callers that only need probing, not conversion.
pub fn resolve_any() -> Result<Runtime> {
    resolve_impl("<any>", &[], candidates(), &|p| caps_for(p))
}

/// Cheap existence check (no capability probing): is any ffmpeg+ffprobe
/// pair visible to the resolver?
pub fn any_ffmpeg_present() -> bool {
    !candidates().is_empty()
}

/// Resolve a runtime against an explicit capability list, for helpers that
/// know what they need but not the whole tool (image decode/encode paths).
pub fn resolve_with_caps(tool_id: &str, required: &[Capability]) -> Result<Runtime> {
    resolve_impl(tool_id, required, candidates(), &|p| caps_for(p))
}

fn demuxer_for(ext: &str) -> Option<&'static str> {
    Some(match ext {
        // HEIC/AVIF are BMFF brands and demux through mov (verified on the
        // pinned build; there is no separate heif demuxer in it).
        "mp4" | "mov" | "m4a" | "3gp" | "heic" | "heif" | "avif" => "mov",
        "mkv" | "webm" => "matroska",
        "avi" => "avi",
        "gif" => "gif",
        "wmv" | "wma" => "asf",
        "flv" => "flv",
        "mpg" | "mpeg" => "mpeg",
        "wav" => "wav",
        "mp3" => "mp3",
        "flac" => "flac",
        "ogg" | "opus" => "ogg",
        _ => return None,
    })
}

fn muxer_for(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "mp4" => "mp4",
        "mov" => "mov",
        "mkv" => "matroska",
        "webm" => "webm",
        "avi" => "avi",
        "gif" => "gif",
        "mp3" => "mp3",
        "wav" => "wav",
        "flac" => "flac",
        "m4a" => "ipod",
        "ogg" => "ogg",
        "opus" => "opus",
        "avif" => "avif",
        "jpg" | "png" => "image2",
        _ => return None,
    })
}

fn input_demuxers(tool: &Tool) -> Vec<Capability> {
    tool.input_formats
        .iter()
        .filter_map(|ext| demuxer_for(ext).map(Capability::Demuxer))
        .collect()
}

/// Capabilities `tool` needs from the FFmpeg build. Mirrors the argument
/// builders in `tools/` — keep in sync when those change. Built-in
/// encoders (aac, pcm_s16le, flac, mpeg4, gif, mjpeg, png) are omitted:
/// they exist in every build; the checks target what actually varies
/// (external-library encoders, demuxers/muxers, filters, hevc/av1).
/// WebP-output tools declare libwebp unconditionally even though the
/// lossless path uses the `image` crate — over-declaring is deliberate.
pub fn required_caps(tool: &Tool) -> Vec<Capability> {
    use Capability::*;
    let input = tool.input_formats.first().copied().unwrap_or("");
    let demux = |ext: &str| Demuxer(demuxer_for(ext).unwrap_or("mov"));
    let out_mux = || Muxer(muxer_for(tool.output_format).unwrap_or("mp4"));
    match tool.id {
        "mov-to-mp4" | "mkv-to-mp4" | "avi-to-mp4" | "webm-to-mp4" | "wmv-to-mp4"
        | "flv-to-mp4" | "mpg-to-mp4" | "3gp-to-mp4" | "mp4-to-mov" | "mp4-to-mkv" => {
            vec![demux(input), Encoder("libx264"), out_mux()]
        }
        "mp4-to-avi" => vec![Demuxer("mov"), Encoder("libmp3lame"), Muxer("avi")],
        "mp4-to-webm" => vec![
            Demuxer("mov"),
            Encoder("libvpx-vp9"),
            Encoder("libopus"),
            Muxer("webm"),
        ],
        "gif-to-mp4" => vec![
            Demuxer("gif"),
            Filter("scale"),
            Encoder("libx264"),
            Muxer("mp4"),
        ],
        "mp4-to-gif" | "mov-to-gif" | "webm-to-gif" => vec![
            demux(input),
            Filter("fps"),
            Filter("scale"),
            Filter("palettegen"),
            Filter("paletteuse"),
            Muxer("gif"),
        ],
        "mp4-to-mp3" | "wav-to-mp3" | "m4a-to-mp3" | "flac-to-mp3" | "ogg-to-mp3"
        | "opus-to-mp3" | "wma-to-mp3" => {
            vec![demux(input), Encoder("libmp3lame"), Muxer("mp3")]
        }
        "mp3-to-wav" | "flac-to-wav" | "mp4-to-wav" => vec![demux(input), Muxer("wav")],
        "wav-to-flac" => vec![Demuxer("wav"), Muxer("flac")],
        "mp3-to-m4a" => vec![Demuxer("mp3"), Muxer("ipod")],
        "mp3-to-ogg" => vec![Demuxer("mp3"), Encoder("libvorbis"), Muxer("ogg")],
        "video-editor" => {
            let mut caps = input_demuxers(tool);
            caps.extend([
                Encoder("libx264"),
                Muxer("mp4"),
                Filter("crop"),
                Filter("pad"),
                Filter("gblur"),
                Filter("overlay"),
                Filter("split"),
                Filter("scale"),
            ]);
            caps
        }
        "audio-cropper" => {
            // Issue #23: the output keeps the input extension, so any
            // accepted input can require its own encoder. Declare the
            // union of the variable encoders audio_codec_args can select
            // (built-ins like aac/pcm_s16le/flac stay omitted per the
            // rule above) — matching only the first input's encoder
            // under-declared ogg/opus/wma jobs.
            let mut caps = input_demuxers(tool);
            caps.push(Filter("afade"));
            for ext in tool.input_formats {
                match *ext {
                    "mp3" => caps.push(Encoder("libmp3lame")),
                    "ogg" => caps.push(Encoder("libvorbis")),
                    "opus" => caps.push(Encoder("libopus")),
                    "wma" => caps.push(Encoder("wmav2")),
                    _ => {}
                }
            }
            caps
        }
        "video-to-frames" => {
            let mut caps = input_demuxers(tool);
            caps.extend([Filter("fps"), Muxer("image2")]);
            caps
        }
        "privacy-cleaner" => vec![
            // mp4/mov remux strip, avif remux strip (heic strip warns
            // instead of converting, so it needs no runtime).
            Demuxer("mov"),
            Muxer("mp4"),
            Muxer("mov"),
            Muxer("avif"),
            Decoder("av1"),
        ],
        "heic-to-jpg" | "heic-to-png" | "heic-to-pdf" => {
            vec![Demuxer("mov"), Decoder("hevc")]
        }
        "avif-to-jpg" => vec![Demuxer("mov"), Decoder("av1")],
        "jpg-to-webp" | "png-to-webp" => vec![Encoder("libwebp")],
        "image-resizer" => vec![
            // Issue #24: HEIC/AVIF inputs were removed (no encoders for
            // its "same" output), so the mov/hevc/av1 decode caps are
            // gone too. WebP outputs still encode through FFmpeg's
            // libwebp (encode_webp). The AI-upscale option uses the
            // realesrgan binary, resolved separately (tools/upscale.rs).
            Encoder("libwebp"),
        ],
        _ => Vec::new(),
    }
}

/// Capabilities one concrete job needs — the job-level refinement of
/// [`required_caps`] (issue #23). `input_ext` is the actual input's
/// extension; `output_ext` is the job's output extension with "same"
/// already resolved by the caller. The specialization only ever narrows
/// what a job declares, never widens it:
///
/// - Demuxers: only the actual input's demuxer is kept, plus any
///   demuxer not attributable to an accepted input format (e.g. concat).
/// - Decoders: when the input extension maps to a specific decoder
///   (heic/heif → hevc, avif → av1), only that decoder is kept.
/// - Encoders: derived from the output extension for the "same"-output
///   editors (audio-cropper, image-resizer); built-in encoders need no
///   capability. Other tools keep their tool-level encoders.
/// - audio-cropper's `afade` filter is declared only when a fade is on.
pub fn required_caps_for_job(
    tool: &Tool,
    input_ext: &str,
    output_ext: &str,
    options: &Options,
) -> Vec<Capability> {
    use Capability::*;
    let mut caps = required_caps(tool);
    if caps.is_empty() {
        return caps;
    }

    if caps.iter().any(|c| matches!(c, Demuxer(_))) {
        let actual = demuxer_for(input_ext);
        caps.retain(|c| match c {
            Demuxer(name) => {
                Some(*name) == actual
                    || !tool
                        .input_formats
                        .iter()
                        .any(|ext| demuxer_for(ext) == Some(*name))
            }
            _ => true,
        });
        if let Some(name) = actual {
            let cap = Demuxer(name);
            if !caps.contains(&cap) {
                caps.push(cap);
            }
        }
    }

    if caps.iter().any(|c| matches!(c, Decoder(_))) {
        let mapped = match input_ext {
            "heic" | "heif" => Some("hevc"),
            "avif" => Some("av1"),
            _ => None,
        };
        if let Some(decoder) = mapped {
            caps.retain(|c| !matches!(c, Decoder(_)));
            caps.push(Decoder(decoder));
        }
    }

    match tool.id {
        "audio-cropper" => {
            caps.retain(|c| !matches!(c, Encoder(_)));
            match output_ext {
                "mp3" => caps.push(Encoder("libmp3lame")),
                "ogg" => caps.push(Encoder("libvorbis")),
                "opus" => caps.push(Encoder("libopus")),
                "wma" => caps.push(Encoder("wmav2")),
                // Built-in encoders (aac, pcm_s16le, flac) exist in
                // every build and stay undeclared per the rule above.
                _ => {}
            }
            let fades = options.flag("fade_in", false) || options.flag("fade_out", false);
            if !fades {
                caps.retain(|c| !matches!(c, Filter("afade")));
            }
        }
        "image-resizer" => {
            caps.retain(|c| !matches!(c, Encoder(_)));
            if output_ext == "webp" {
                caps.push(Encoder("libwebp"));
            }
        }
        _ => {}
    }

    // input_demuxers can declare the same demuxer twice (ogg and opus
    // both demux through "ogg"); job-level lists stay deduplicated.
    let mut unique: Vec<Capability> = Vec::with_capacity(caps.len());
    for cap in caps {
        if !unique.contains(&cap) {
            unique.push(cap);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::TOOLS;
    use crate::types::{OptionValue, ToolKind};

    fn job_caps(tool_id: &str, input_ext: &str, output_ext: &str) -> Vec<Capability> {
        let tool = crate::registry::find_tool(tool_id).unwrap();
        required_caps_for_job(tool, input_ext, output_ext, &Options::new())
    }

    fn demuxer_names(caps: &[Capability]) -> Vec<&'static str> {
        caps.iter()
            .filter_map(|c| match c {
                Capability::Demuxer(n) => Some(*n),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn job_caps_audio_cropper_specializes_encoder_and_demuxers() {
        // Issue #23: an ogg job needs libvorbis only — not the union of
        // every variable encoder the tool-level caps declare.
        let caps = job_caps("audio-cropper", "ogg", "ogg");
        assert!(caps.contains(&Capability::Encoder("libvorbis")));
        for other in ["libmp3lame", "libopus", "wmav2"] {
            assert!(
                !caps.contains(&Capability::Encoder(other)),
                "unexpected {other}"
            );
        }
        assert_eq!(demuxer_names(&caps), vec!["ogg"]);
        // No fades requested: afade is not needed.
        assert!(!caps.contains(&Capability::Filter("afade")));
    }

    #[test]
    fn job_caps_audio_cropper_fades_add_afade() {
        let tool = crate::registry::find_tool("audio-cropper").unwrap();
        let mut options = Options::new();
        options.insert("fade_in".to_string(), OptionValue::Bool(true));
        let caps = required_caps_for_job(tool, "mp3", "mp3", &options);
        assert!(caps.contains(&Capability::Filter("afade")));
        assert!(caps.contains(&Capability::Encoder("libmp3lame")));
        assert_eq!(demuxer_names(&caps), vec!["mp3"]);
    }

    #[test]
    fn job_caps_image_resizer_only_needs_libwebp_for_webp() {
        // Issue #23/#24: png output encodes through the image crate —
        // fully offline, no FFmpeg capability at all.
        assert!(job_caps("image-resizer", "png", "png").is_empty());
        assert_eq!(
            job_caps("image-resizer", "png", "webp"),
            vec![Capability::Encoder("libwebp")]
        );
    }

    #[test]
    fn job_caps_heic_decode_keeps_mov_and_hevc() {
        assert_eq!(
            job_caps("heic-to-jpg", "heic", "jpg"),
            vec![Capability::Demuxer("mov"), Capability::Decoder("hevc")]
        );
    }

    #[test]
    fn job_caps_multi_format_tool_drops_sibling_demuxers() {
        // video-editor accepts many containers; an mp4 job needs only
        // the mov demuxer, not every sibling's.
        let caps = job_caps("video-editor", "mp4", "mp4");
        assert_eq!(demuxer_names(&caps), vec!["mov"]);
    }

    #[test]
    fn audio_cropper_declares_every_variable_encoder() {
        // Issue #23: the cropper's output keeps the input extension, so
        // gating must cover every encoder its builder can select — not
        // just the first input format's (mp3).
        let tool = crate::registry::find_tool("audio-cropper").unwrap();
        let caps = required_caps(tool);
        for encoder in ["libmp3lame", "libvorbis", "libopus", "wmav2"] {
            assert!(
                caps.contains(&Capability::Encoder(encoder)),
                "audio-cropper missing Encoder({encoder}) in {caps:?}"
            );
        }
    }

    #[test]
    fn parse_demuxer_aliases() {
        let out = "Formats:\n D.. = Demuxing supported\n ---\n D   3dostr          3DO STR\n D   mov,mp4,m4a,3gp,3g2,mj2 QuickTime / MOV\n";
        let names = parse_list(out);
        for alias in ["3dostr", "mov", "mp4", "m4a", "3gp", "3g2", "mj2"] {
            assert!(names.contains(alias), "missing alias {alias}");
        }
    }

    #[test]
    fn parse_ignores_legend_and_header() {
        let out = "Decoders:\n V..... = Video\n ...... = Supports direct rendering\n ------\n V....D hevc                 HEVC\n A....D aac                  AAC\n";
        let names = parse_list(out);
        assert!(names.contains("hevc"));
        assert!(names.contains("aac"));
        assert!(!names.contains("Video"));
        assert!(!names.contains("V....."));
    }

    #[test]
    fn parse_filters_with_flag_prefix() {
        let out = "Filters:\n  T.. = Timeline support\n  | = Source or sink filter\n ------\n TS aap               AA->A      Apply Affine Projection\n .. abench            A->A       Benchmark part of a filtergraph.\n";
        let names = parse_list(out);
        assert!(names.contains("aap"));
        assert!(names.contains("abench"));
        assert!(!names.contains("AA->A"));
    }

    #[test]
    fn every_ffmpeg_routed_tool_declares_caps() {
        for tool in TOOLS {
            let needs = matches!(tool.kind, ToolKind::Ffmpeg | ToolKind::Frames)
                || matches!(
                    tool.id,
                    "video-editor" | "audio-cropper" | "privacy-cleaner"
                )
                || tool
                    .input_formats
                    .iter()
                    .any(|f| matches!(*f, "heic" | "heif" | "avif"))
                || tool.output_format == "webp";
            if needs {
                assert!(
                    !required_caps(tool).is_empty(),
                    "tool '{}' routes via FFmpeg but declares no capabilities",
                    tool.id
                );
            }
        }
    }

    #[test]
    fn gif_tools_require_palette_filters() {
        let tool = crate::registry::find_tool("mp4-to-gif").expect("mp4-to-gif exists");
        let caps = required_caps(tool);
        assert!(caps.contains(&Capability::Filter("palettegen")));
        assert!(caps.contains(&Capability::Filter("paletteuse")));
        assert!(caps.contains(&Capability::Muxer("gif")));
    }

    fn fake_bin(name: &str) -> FfmpegBin {
        FfmpegBin {
            ffmpeg: PathBuf::from(name),
            ffprobe: PathBuf::from(format!("{name}-probe")),
        }
    }

    fn caps_with(encoders: &[&str], demuxers: &[&str], muxers: &[&str]) -> Arc<Caps> {
        Arc::new(Caps {
            demuxers: demuxers.iter().map(|s| s.to_string()).collect(),
            encoders: encoders.iter().map(|s| s.to_string()).collect(),
            muxers: muxers.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        })
    }

    fn tool(id: &'static str) -> &'static Tool {
        crate::registry::find_tool(id).expect("tool exists")
    }

    #[test]
    fn compatible_system_runtime_is_used() {
        let required = required_caps(tool("mp4-to-mov"));
        let caps = caps_with(&["libx264"], &["mov"], &["mov"]);
        let rt = resolve_impl(
            "mp4-to-mov",
            &required,
            vec![(RuntimeSource::System, fake_bin("sys"))],
            &|_| Ok(Arc::clone(&caps)),
        )
        .expect("system runtime capable");
        assert_eq!(rt.source, RuntimeSource::System);
    }

    #[test]
    fn override_beats_system() {
        let required = required_caps(tool("mp4-to-mov"));
        let caps = caps_with(&["libx264"], &["mov"], &["mov"]);
        let rt = resolve_impl(
            "mp4-to-mov",
            &required,
            vec![
                (RuntimeSource::Override, fake_bin("ovr")),
                (RuntimeSource::System, fake_bin("sys")),
            ],
            &|_| Ok(Arc::clone(&caps)),
        )
        .expect("override capable");
        assert_eq!(rt.source, RuntimeSource::Override);
    }

    #[test]
    fn incompatible_system_falls_through_to_user_data() {
        let required = required_caps(tool("mp4-to-mov"));
        let rich = caps_with(&["libx264"], &["mov"], &["mov"]);
        let poor = caps_with(&[], &["mov"], &["mov"]);
        let rt = resolve_impl(
            "mp4-to-mov",
            &required,
            vec![
                (RuntimeSource::System, fake_bin("sys")),
                (RuntimeSource::UserData, fake_bin("user")),
            ],
            &|p| {
                if p == Path::new("sys") {
                    Ok(Arc::clone(&poor))
                } else {
                    Ok(Arc::clone(&rich))
                }
            },
        )
        .expect("user-data runtime capable");
        assert_eq!(rt.source, RuntimeSource::UserData);
    }

    #[test]
    fn no_capable_runtime_reports_missing() {
        let required = required_caps(tool("mp4-to-mov"));
        let poor = caps_with(&[], &["mov"], &["mov"]);
        let err = resolve_impl(
            "mp4-to-mov",
            &required,
            vec![(RuntimeSource::System, fake_bin("sys"))],
            &|_| Ok(Arc::clone(&poor)),
        )
        .expect_err("nothing capable");
        match err {
            Error::RuntimeRequired { tool, reason } => {
                assert_eq!(tool, "mp4-to-mov");
                assert!(reason.contains("libx264"), "reason: {reason}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn no_candidates_reports_not_found() {
        let err = resolve_impl("mp4-to-mov", &[], vec![], &|_| {
            panic!("no candidate should be probed")
        })
        .expect_err("no candidates");
        match err {
            Error::RuntimeRequired { reason, .. } => {
                assert!(reason.contains("no FFmpeg found"), "reason: {reason}")
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    /// Against a real binary when one is available (CI sets
    /// FORMATSHIFT_FFMPEG_DIR); skipped elsewhere. Validates the list
    /// parser end to end against real ffmpeg output.
    #[test]
    fn real_binary_has_expected_caps() {
        let Ok(rt) = resolve_any() else {
            eprintln!("skipping: no FFmpeg runtime available");
            return;
        };
        let caps = caps_for(&rt.bin.ffmpeg).expect("probe real binary");
        for cap in [
            Capability::Encoder("libx264"),
            Capability::Demuxer("mov"),
            Capability::Decoder("hevc"),
            Capability::Muxer("mp4"),
            Capability::Filter("scale"),
        ] {
            assert!(caps.has(&cap), "real binary missing {}", cap.describe());
        }
    }
}
