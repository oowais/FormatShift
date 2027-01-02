//! Argument-builder tests: assert the exact FFmpeg arguments per tool and
//! option combination.

use formatshift_core::ffmpeg::{StreamCodec, StreamInfo};
use formatshift_core::registry::{find_tool, tools};
use formatshift_core::tools::convert::{build_ffmpeg_args, plan_remux};
use formatshift_core::types::{OptionValue, Options, ToolKind};
use std::path::Path;

fn opts(pairs: &[(&str, OptionValue)]) -> Options {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn choice(v: &str) -> OptionValue {
    OptionValue::Choice(v.to_string())
}

fn args_for(tool_id: &str, options: Options) -> Vec<String> {
    let tool = find_tool(tool_id).expect("tool exists");
    build_ffmpeg_args(
        tool,
        Path::new("input.bin"),
        Path::new("output.bin"),
        &options,
        None,
    )
    .expect("args build")
}

fn streams(video: Option<&str>, audio: Option<&str>) -> StreamInfo {
    let mut all = Vec::new();
    if let Some(v) = video {
        all.push(StreamCodec {
            codec_type: "video".into(),
            codec_name: v.into(),
        });
    }
    if let Some(a) = audio {
        all.push(StreamCodec {
            codec_type: "audio".into(),
            codec_name: a.into(),
        });
    }
    StreamInfo {
        streams: all,
        width: 128,
        height: 96,
        duration: 1.0,
        fps: 0.0,
    }
}

fn multi_streams(kinds: &[(&str, &str)]) -> StreamInfo {
    StreamInfo {
        streams: kinds
            .iter()
            .map(|(t, c)| StreamCodec {
                codec_type: t.to_string(),
                codec_name: c.to_string(),
            })
            .collect(),
        width: 128,
        height: 96,
        duration: 1.0,
        fps: 0.0,
    }
}

/// Assert `args` contains `pair` as consecutive elements.
fn assert_pair(args: &[String], a: &str, b: &str) {
    let found = args.windows(2).any(|w| w[0] == a && w[1] == b);
    assert!(found, "expected pair [{a}, {b}] in {args:?}");
}

fn assert_absent(args: &[String], flag: &str) {
    assert!(
        !args.iter().any(|a| a == flag),
        "did not expect {flag} in {args:?}"
    );
}

#[test]
fn every_ffmpeg_tool_has_a_builder() {
    for tool in tools() {
        if tool.kind != ToolKind::Ffmpeg {
            continue;
        }
        build_ffmpeg_args(
            tool,
            Path::new("in.bin"),
            Path::new("out.bin"),
            &Options::new(),
            None,
        )
        .unwrap_or_else(|e| panic!("{}: {e}", tool.id));
    }
}

#[test]
fn gif_defaults_match_reference_spec() {
    let args = args_for("mp4-to-gif", Options::new());
    let vf = args
        .windows(2)
        .find(|w| w[0] == "-vf")
        .map(|w| w[1].clone())
        .expect("-vf present");
    assert!(vf.contains("fps=15"), "default 15 fps: {vf}");
    assert!(
        vf.contains("scale=480:-1:flags=lanczos"),
        "default width 480: {vf}"
    );
    assert!(
        vf.contains("palettegen") && vf.contains("paletteuse"),
        "palette flow: {vf}"
    );
    assert_pair(&args, "-loop", "0");
    assert_pair(&args, "-map_metadata", "-1");
    assert_eq!(args.last().unwrap(), "output.bin");
}

#[test]
fn gif_options_override_defaults() {
    let options = opts(&[
        ("width", choice("same")),
        ("fps", choice("25")),
        (
            "trim",
            OptionValue::Range {
                from: "1.5".into(),
                to: "3".into(),
            },
        ),
    ]);
    let args = args_for("mp4-to-gif", options);
    let vf = args
        .windows(2)
        .find(|w| w[0] == "-vf")
        .map(|w| w[1].clone())
        .unwrap();
    assert!(vf.contains("fps=25"), "{vf}");
    assert!(!vf.contains("scale="), "width=same must not scale: {vf}");
    assert_pair(&args, "-ss", "1.5");
    assert_pair(&args, "-to", "3");
}

#[test]
fn gif_trim_empty_means_whole_video() {
    let options = opts(&[(
        "trim",
        OptionValue::Range {
            from: String::new(),
            to: String::new(),
        },
    )]);
    let args = args_for("mov-to-gif", options);
    assert_absent(&args, "-ss");
    assert_absent(&args, "-to");
}

#[test]
fn video_to_mp4_quality_and_faststart() {
    let high = args_for("mov-to-mp4", opts(&[("quality", choice("high"))]));
    assert_pair(&high, "-crf", "18");
    assert_pair(&high, "-c:v", "libx264");
    assert_pair(&high, "-c:a", "aac");
    assert_pair(&high, "-movflags", "+faststart");
    assert_pair(&high, "-map_metadata", "-1");

    let small = args_for("mkv-to-mp4", opts(&[("quality", choice("small"))]));
    assert_pair(&small, "-crf", "28");

    let mkv = args_for("mp4-to-mkv", Options::new());
    assert_absent(&mkv, "+faststart");
}

#[test]
fn webm_uses_vp9_and_opus() {
    let args = args_for("mp4-to-webm", Options::new());
    assert_pair(&args, "-c:v", "libvpx-vp9");
    assert_pair(&args, "-crf", "32");
    assert_pair(&args, "-b:v", "0");
    assert_pair(&args, "-c:a", "libopus");
    assert_pair(&args, "-map_metadata", "-1");
}

#[test]
fn gif_to_mp4_is_h264_with_even_dimensions() {
    let args = args_for("gif-to-mp4", Options::new());
    assert_pair(&args, "-c:v", "libx264");
    assert_pair(&args, "-crf", "20");
    assert_pair(&args, "-movflags", "+faststart");
    assert_pair(&args, "-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2");
    assert!(args.iter().any(|a| a == "-an"), "expected -an in {args:?}");
}

#[test]
fn mp4_to_avi_is_legacy_mpeg4() {
    let args = args_for("mp4-to-avi", Options::new());
    assert_pair(&args, "-c:v", "mpeg4");
    assert_pair(&args, "-c:a", "libmp3lame");
}

#[test]
fn audio_to_mp3_keeps_music_tags() {
    // Audio → audio conversions keep basic tags (music files).
    let args = args_for("wav-to-mp3", Options::new());
    assert_pair(&args, "-c:a", "libmp3lame");
    assert_pair(&args, "-q:a", "2");
    assert_absent(&args, "-map_metadata");

    let small = args_for("flac-to-mp3", opts(&[("quality", choice("small"))]));
    assert_pair(&small, "-q:a", "5");
}

#[test]
fn video_audio_extraction_strips_metadata() {
    let args = args_for("mp4-to-mp3", Options::new());
    assert_pair(&args, "-vn", "-c:a");
    assert_pair(&args, "-map_metadata", "-1");

    let wav = args_for("mp4-to-wav", Options::new());
    assert_pair(&wav, "-c:a", "pcm_s16le");
    assert_pair(&wav, "-map_metadata", "-1");
}

#[test]
fn lossless_audio_targets() {
    let wav = args_for("mp3-to-wav", Options::new());
    assert_pair(&wav, "-c:a", "pcm_s16le");
    assert_absent(&wav, "-map_metadata");

    let flac = args_for("wav-to-flac", Options::new());
    assert_pair(&flac, "-c:a", "flac");

    let m4a = args_for("mp3-to-m4a", Options::new());
    assert_pair(&m4a, "-c:a", "aac");
    assert_pair(&m4a, "-b:a", "192k");
    let m4a_best = args_for("mp3-to-m4a", opts(&[("quality", choice("best"))]));
    assert_pair(&m4a_best, "-b:a", "256k");

    let ogg = args_for("mp3-to-ogg", Options::new());
    assert_pair(&ogg, "-c:a", "libvorbis");
    assert_pair(&ogg, "-q:a", "5");
}

// ---------------------------------------------------------------------------
// Remux before re-encode
// ---------------------------------------------------------------------------

#[test]
fn remux_planned_when_codecs_fit_container() {
    let mov_to_mp4 = find_tool("mov-to-mp4").unwrap();
    assert!(plan_remux(mov_to_mp4, &streams(Some("h264"), Some("aac"))));
    assert!(plan_remux(mov_to_mp4, &streams(Some("hevc"), None)));

    let mp4_to_mkv = find_tool("mp4-to-mkv").unwrap();
    assert!(plan_remux(mp4_to_mkv, &streams(Some("h264"), Some("aac"))));
    assert!(plan_remux(mp4_to_mkv, &streams(Some("vp9"), Some("opus"))));
}

#[test]
fn remux_rejected_when_codecs_do_not_fit() {
    // VP9 does not belong in MP4.
    let webm_to_mp4 = find_tool("webm-to-mp4").unwrap();
    assert!(!plan_remux(
        webm_to_mp4,
        &streams(Some("vp9"), Some("opus"))
    ));

    // H.264 does not belong in WebM.
    let mp4_to_webm = find_tool("mp4-to-webm").unwrap();
    assert!(!plan_remux(
        mp4_to_webm,
        &streams(Some("h264"), Some("aac"))
    ));

    // DTS audio does not belong in MP4.
    let mkv_to_mp4 = find_tool("mkv-to-mp4").unwrap();
    assert!(!plan_remux(mkv_to_mp4, &streams(Some("h264"), Some("dts"))));

    // GIF targets never remux; audio tools always re-encode.
    let mp4_to_gif = find_tool("mp4-to-gif").unwrap();
    assert!(!plan_remux(mp4_to_gif, &streams(Some("h264"), Some("aac"))));
    let wav_to_mp3 = find_tool("wav-to-mp3").unwrap();
    assert!(!plan_remux(wav_to_mp3, &streams(None, Some("pcm_s16le"))));

    // mp4-to-avi deliberately re-encodes to legacy codecs.
    let mp4_to_avi = find_tool("mp4-to-avi").unwrap();
    assert!(!plan_remux(mp4_to_avi, &streams(Some("h264"), Some("aac"))));
}

#[test]
fn remux_args_are_stream_copy() {
    let tool = find_tool("mov-to-mp4").unwrap();
    let args = build_ffmpeg_args(
        tool,
        Path::new("in.mov"),
        Path::new("out.mp4"),
        &Options::new(),
        Some(&streams(Some("h264"), Some("aac"))),
    )
    .expect("args build");
    assert_pair(&args, "-c", "copy");
    assert_pair(&args, "-movflags", "+faststart");
    assert_pair(&args, "-map_metadata", "-1");
    // Explicit maps: all A/V streams kept, subs/data dropped.
    assert_pair(&args, "-map", "0:v?");
    assert_pair(&args, "-map", "0:a?");
    assert!(args.iter().any(|a| a == "-sn"), "subs dropped: {args:?}");
    assert!(args.iter().any(|a| a == "-dn"), "data dropped: {args:?}");
    assert!(
        !args.iter().any(|a| a == "libx264"),
        "no re-encode: {args:?}"
    );
}

#[test]
fn remux_checks_every_stream_and_ignores_subtitles() {
    let mkv_to_mp4 = find_tool("mkv-to-mp4").unwrap();

    // h264 + aac + subrip: subtitles are dropped by the explicit maps, so
    // the remux is still planned (and succeeds at runtime).
    let with_subs = multi_streams(&[("video", "h264"), ("audio", "aac"), ("subtitle", "subrip")]);
    assert!(plan_remux(mkv_to_mp4, &with_subs));

    // A second, container-incompatible audio track blocks the remux: every
    // mapped stream must fit the target, not just the first one probed.
    let two_audio = multi_streams(&[("video", "h264"), ("audio", "aac"), ("audio", "dts")]);
    assert!(!plan_remux(mkv_to_mp4, &two_audio));

    // A second, incompatible video track blocks it too.
    let two_video = multi_streams(&[("video", "h264"), ("video", "vp9"), ("audio", "aac")]);
    assert!(!plan_remux(mkv_to_mp4, &two_video));

    // No video stream at all: never a remux.
    let audio_only = multi_streams(&[("audio", "aac")]);
    assert!(!plan_remux(mkv_to_mp4, &audio_only));
}

#[test]
fn reencode_args_drop_subtitle_and_data_streams() {
    // Re-encode paths must not let default stream selection pull e.g. SRT
    // subtitles into an MP4 output either.
    let args = args_for("mkv-to-mp4", Options::new());
    assert!(args.iter().any(|a| a == "-sn"), "subs dropped: {args:?}");
    assert!(args.iter().any(|a| a == "-dn"), "data dropped: {args:?}");

    // Audio-only targets are unaffected.
    let mp3 = args_for("wav-to-mp3", Options::new());
    assert!(!mp3.iter().any(|a| a == "-sn"), "no -sn for audio: {mp3:?}");
}
