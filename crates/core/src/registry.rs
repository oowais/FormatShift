//! The tool registry: all 53 tools as declarative data.
//!
//! Adding a converter = adding one [`Tool`] definition here. The UI
//! (sidebar counts, category grid, detail panel, option controls) is
//! generated from this registry.

use crate::types::{AspectMode, Category, OptionSpec, Tool, ToolKind};

// ---------------------------------------------------------------------------
// Shared option sets
// ---------------------------------------------------------------------------

const NO_OPTIONS: &[OptionSpec] = &[];

/// Quality preset for video encodes (maps to CRF presets in the engine).
const VIDEO_QUALITY: &[OptionSpec] = &[OptionSpec::Segmented {
    id: "quality",
    label: "Quality",
    choices: &[
        ("high", "High"),
        ("balanced", "Balanced"),
        ("small", "Small file"),
    ],
    default: "balanced",
    hint: None,
}];

/// Reference option set for GIF creation (MP4→GIF, MOV→GIF, WEBM→GIF).
const GIF_OPTIONS: &[OptionSpec] = &[
    OptionSpec::Segmented {
        id: "width",
        label: "Width",
        choices: &[
            ("320", "320"),
            ("480", "480"),
            ("720", "720"),
            ("same", "Same"),
        ],
        default: "480",
        hint: None,
    },
    OptionSpec::Segmented {
        id: "fps",
        label: "Smoothness",
        choices: &[("10", "10 fps"), ("15", "15 fps"), ("25", "25 fps")],
        default: "15",
        hint: Some("A good balance."),
    },
    OptionSpec::TextRange {
        id: "trim",
        label: "Part to use",
    },
];

/// Quality preset for lossy audio encodes (maps to VBR quality in the engine).
const AUDIO_QUALITY: &[OptionSpec] = &[OptionSpec::Segmented {
    id: "quality",
    label: "Quality",
    choices: &[
        ("best", "Best"),
        ("balanced", "Balanced"),
        ("small", "Small file"),
    ],
    default: "balanced",
    hint: None,
}];

/// Quality slider for lossy image encodes (JPG, WebP, AVIF outputs).
const IMAGE_QUALITY: &[OptionSpec] = &[OptionSpec::Slider {
    id: "quality",
    label: "Quality",
    min: 1.0,
    max: 100.0,
    default: 90.0,
}];

const SVG_SIZE: &[OptionSpec] = &[OptionSpec::Segmented {
    id: "size",
    label: "Size",
    choices: &[
        ("512", "512 px"),
        ("1024", "1024 px"),
        ("2048", "2048 px"),
        ("original", "Original"),
    ],
    default: "original",
    hint: None,
}];

const ICO_SIZES: &[OptionSpec] = &[OptionSpec::Segmented {
    id: "sizes",
    label: "Sizes",
    choices: &[
        ("32", "32 px"),
        ("64", "64 px"),
        ("128", "128 px"),
        ("256", "256 px"),
        ("all", "All sizes"),
    ],
    default: "all",
    hint: None,
}];

const PDF_PAGE: &[OptionSpec] = &[OptionSpec::Segmented {
    id: "page",
    label: "Page size",
    choices: &[("fit", "Fit image"), ("a4", "A4"), ("letter", "Letter")],
    default: "fit",
    hint: None,
}];

const PDF_DPI: &[OptionSpec] = &[OptionSpec::Segmented {
    id: "dpi",
    label: "Resolution",
    choices: &[("72", "72 dpi"), ("150", "150 dpi"), ("300", "300 dpi")],
    default: "150",
    hint: None,
}];

const VIDEO_EDITOR_OPTIONS: &[OptionSpec] = &[
    OptionSpec::TextRange {
        id: "trim",
        label: "Trim",
    },
    OptionSpec::Toggle {
        id: "mute",
        label: "Mute audio",
        default: false,
    },
    OptionSpec::AspectRatio {
        id: "aspect",
        label: "Aspect ratio",
        ratios: &[
            ("original", "Original"),
            ("16:9", "16:9"),
            ("9:16", "9:16"),
            ("4:5", "4:5"),
            ("5:4", "5:4"),
            ("1:1", "1:1"),
        ],
        modes: &[AspectMode::Crop, AspectMode::Blur, AspectMode::Bars],
        default_ratio: "original",
        default_mode: AspectMode::Crop,
    },
    // Phase D: quality and resolution pills (reference layout).
    OptionSpec::Segmented {
        id: "quality",
        label: "Quality",
        choices: &[("high", "High"), ("small", "Small file")],
        default: "high",
        hint: None,
    },
    OptionSpec::Segmented {
        id: "resolution",
        label: "Resolution",
        choices: &[("same", "Same"), ("1080p", "1080p"), ("720p", "720p")],
        default: "same",
        hint: None,
    },
    // Phase C2: free-form crop rectangle, manipulated via drag handles
    // in the editor workspace overlay. Not rendered in the detail panel.
    OptionSpec::CropRect {
        id: "crop_rect",
        label: "Crop area",
    },
];

const AUDIO_CROPPER_OPTIONS: &[OptionSpec] = &[
    OptionSpec::TextRange {
        id: "segment",
        label: "Keep segment",
    },
    OptionSpec::Toggle {
        id: "fade_in",
        label: "Soft fade-in",
        default: false,
    },
    OptionSpec::Toggle {
        id: "fade_out",
        label: "Soft fade-out",
        default: false,
    },
    // Phase D: Save-as format pills; the output extension (and therefore
    // the encoder) follows this choice, "same" keeps the input format.
    OptionSpec::Segmented {
        id: "format",
        label: "Save as",
        choices: &[
            ("same", "Same type"),
            ("mp3", "MP3"),
            ("wav", "WAV"),
            ("m4a", "M4A"),
        ],
        default: "same",
        hint: None,
    },
];

const IMAGE_RESIZER_OPTIONS: &[OptionSpec] = &[
    OptionSpec::Slider {
        id: "scale",
        label: "Scale",
        min: 10.0,
        max: 400.0,
        default: 100.0,
    },
    OptionSpec::Text {
        id: "width",
        label: "Width (px)",
    },
    OptionSpec::Text {
        id: "height",
        label: "Height (px)",
    },
    OptionSpec::Toggle {
        id: "keep_aspect",
        label: "Keep aspect ratio",
        default: true,
    },
    OptionSpec::AspectRatio {
        id: "aspect",
        label: "Aspect ratio",
        ratios: &[
            ("original", "Original"),
            ("16:9", "16:9"),
            ("9:16", "9:16"),
            ("5:4", "5:4"),
            ("4:5", "4:5"),
            ("1:1", "1:1"),
        ],
        modes: &[AspectMode::Crop, AspectMode::Blur, AspectMode::Bars],
        default_ratio: "original",
        default_mode: AspectMode::Crop,
    },
    OptionSpec::Segmented {
        id: "upscale",
        label: "AI upscale",
        choices: &[("none", "Off"), ("2x", "2x"), ("4x", "4x")],
        default: "none",
        hint: Some("Runs offline on your GPU."),
    },
];

const FRAMES_OPTIONS: &[OptionSpec] = &[
    OptionSpec::Segmented {
        id: "interval",
        label: "Extract",
        choices: &[
            ("all", "Every frame"),
            ("0.2", "Every 0.2 s"),
            ("1", "Every 1 s"),
            ("10", "Every 10 s"),
        ],
        default: "1",
        hint: None,
    },
    OptionSpec::Segmented {
        id: "output",
        label: "Output",
        choices: &[("folder", "JPG folder"), ("pdf", "Single PDF")],
        default: "folder",
        hint: None,
    },
];

// Common input format lists
const VIDEO_INPUTS: &[&str] = &[
    "mp4", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "3gp", "gif",
];
const AUDIO_INPUTS: &[&str] = &["mp3", "wav", "flac", "m4a", "ogg", "opus", "wma"];
/// Image Resizer inputs: formats with both a decoder and an encoder.
/// Its output is "same", so decode-only formats (HEIC/AVIF decode via
/// FFmpeg but have no encoder — issue #24) would accept jobs that can
/// never finish; converting those stays available via the *-to-jpg/png
/// tools.
const RESIZER_INPUTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tiff"];
const CLEANER_INPUTS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "heic", "heif", "avif", "mp4", "mov",
];

// ---------------------------------------------------------------------------
// The registry
// ---------------------------------------------------------------------------

pub static TOOLS: &[Tool] = &[
    // -- Video (16) ---------------------------------------------------------
    Tool {
        id: "mp4-to-gif",
        title: "MP4 → GIF",
        description: "Turn any clip into a looping GIF",
        category: Category::Video,
        input_formats: &["mp4"],
        output_format: "gif",
        options: GIF_OPTIONS,
        kind: ToolKind::Ffmpeg,
        reverse: Some("gif-to-mp4"),
    },
    Tool {
        id: "mov-to-mp4",
        title: "MOV → MP4",
        description: "Play QuickTime videos everywhere",
        category: Category::Video,
        input_formats: &["mov"],
        output_format: "mp4",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mp4-to-mov"),
    },
    Tool {
        id: "mp4-to-mov",
        title: "MP4 → MOV",
        description: "Export MP4 for Apple devices and editors",
        category: Category::Video,
        input_formats: &["mp4"],
        output_format: "mov",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mov-to-mp4"),
    },
    Tool {
        id: "mkv-to-mp4",
        title: "MKV → MP4",
        description: "Unpack Matroska into a universal format",
        category: Category::Video,
        input_formats: &["mkv"],
        output_format: "mp4",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mp4-to-mkv"),
    },
    Tool {
        id: "avi-to-mp4",
        title: "AVI → MP4",
        description: "Modernize legacy AVI files",
        category: Category::Video,
        input_formats: &["avi"],
        output_format: "mp4",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mp4-to-avi"),
    },
    Tool {
        id: "webm-to-mp4",
        title: "WEBM → MP4",
        description: "Save web video for offline playback",
        category: Category::Video,
        input_formats: &["webm"],
        output_format: "mp4",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mp4-to-webm"),
    },
    Tool {
        id: "mp4-to-webm",
        title: "MP4 → WEBM",
        description: "Publish video in an open web format",
        category: Category::Video,
        input_formats: &["mp4"],
        output_format: "webm",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("webm-to-mp4"),
    },
    Tool {
        id: "gif-to-mp4",
        title: "GIF → MP4",
        description: "Turn an animated GIF into a real video",
        category: Category::Video,
        input_formats: &["gif"],
        output_format: "mp4",
        options: NO_OPTIONS,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mp4-to-gif"),
    },
    Tool {
        id: "mov-to-gif",
        title: "MOV → GIF",
        description: "Turn a QuickTime clip into a looping GIF",
        category: Category::Video,
        input_formats: &["mov"],
        output_format: "gif",
        options: GIF_OPTIONS,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "webm-to-gif",
        title: "WEBM → GIF",
        description: "Turn a web clip into a looping GIF",
        category: Category::Video,
        input_formats: &["webm"],
        output_format: "gif",
        options: GIF_OPTIONS,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "mp4-to-mkv",
        title: "MP4 → MKV",
        description: "Wrap video in a flexible Matroska container",
        category: Category::Video,
        input_formats: &["mp4"],
        output_format: "mkv",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mkv-to-mp4"),
    },
    Tool {
        id: "mp4-to-avi",
        title: "MP4 → AVI",
        description: "Export video for legacy tools",
        category: Category::Video,
        input_formats: &["mp4"],
        output_format: "avi",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("avi-to-mp4"),
    },
    Tool {
        id: "wmv-to-mp4",
        title: "WMV → MP4",
        description: "Free Windows Media videos from WMV",
        category: Category::Video,
        input_formats: &["wmv"],
        output_format: "mp4",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "flv-to-mp4",
        title: "FLV → MP4",
        description: "Recover old Flash videos",
        category: Category::Video,
        input_formats: &["flv"],
        output_format: "mp4",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "mpg-to-mp4",
        title: "MPG → MP4",
        description: "Convert MPEG program streams to MP4",
        category: Category::Video,
        input_formats: &["mpg", "mpeg"],
        output_format: "mp4",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "3gp-to-mp4",
        title: "3GP → MP4",
        description: "Convert old mobile recordings to MP4",
        category: Category::Video,
        input_formats: &["3gp"],
        output_format: "mp4",
        options: VIDEO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    // -- Audio (13) ---------------------------------------------------------
    Tool {
        id: "mp4-to-mp3",
        title: "MP4 → MP3",
        description: "Extract the audio track from a video",
        category: Category::Audio,
        input_formats: &["mp4"],
        output_format: "mp3",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "wav-to-mp3",
        title: "WAV → MP3",
        description: "Shrink uncompressed audio",
        category: Category::Audio,
        input_formats: &["wav"],
        output_format: "mp3",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mp3-to-wav"),
    },
    Tool {
        id: "mp3-to-wav",
        title: "MP3 → WAV",
        description: "Decode MP3 to uncompressed audio",
        category: Category::Audio,
        input_formats: &["mp3"],
        output_format: "wav",
        options: NO_OPTIONS,
        kind: ToolKind::Ffmpeg,
        reverse: Some("wav-to-mp3"),
    },
    Tool {
        id: "m4a-to-mp3",
        title: "M4A → MP3",
        description: "Convert iTunes audio to universal MP3",
        category: Category::Audio,
        input_formats: &["m4a"],
        output_format: "mp3",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "flac-to-mp3",
        title: "FLAC → MP3",
        description: "Make lossless audio portable",
        category: Category::Audio,
        input_formats: &["flac"],
        output_format: "mp3",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "ogg-to-mp3",
        title: "OGG → MP3",
        description: "Play Ogg Vorbis anywhere",
        category: Category::Audio,
        input_formats: &["ogg", "oga"],
        output_format: "mp3",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("mp3-to-ogg"),
    },
    Tool {
        id: "opus-to-mp3",
        title: "OPUS → MP3",
        description: "Convert Opus audio to MP3",
        category: Category::Audio,
        input_formats: &["opus"],
        output_format: "mp3",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "wma-to-mp3",
        title: "WMA → MP3",
        description: "Free Windows Media Audio from WMA",
        category: Category::Audio,
        input_formats: &["wma"],
        output_format: "mp3",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "mp4-to-wav",
        title: "MP4 → WAV",
        description: "Extract lossless audio from a video",
        category: Category::Audio,
        input_formats: &["mp4"],
        output_format: "wav",
        options: NO_OPTIONS,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "wav-to-flac",
        title: "WAV → FLAC",
        description: "Compress audio without losing quality",
        category: Category::Audio,
        input_formats: &["wav"],
        output_format: "flac",
        options: NO_OPTIONS,
        kind: ToolKind::Ffmpeg,
        reverse: Some("flac-to-wav"),
    },
    Tool {
        id: "flac-to-wav",
        title: "FLAC → WAV",
        description: "Decode FLAC to uncompressed audio",
        category: Category::Audio,
        input_formats: &["flac"],
        output_format: "wav",
        options: NO_OPTIONS,
        kind: ToolKind::Ffmpeg,
        reverse: Some("wav-to-flac"),
    },
    Tool {
        id: "mp3-to-m4a",
        title: "MP3 → M4A",
        description: "Move MP3 into an AAC container",
        category: Category::Audio,
        input_formats: &["mp3"],
        output_format: "m4a",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: None,
    },
    Tool {
        id: "mp3-to-ogg",
        title: "MP3 → OGG",
        description: "Convert MP3 to open Ogg Vorbis",
        category: Category::Audio,
        input_formats: &["mp3"],
        output_format: "ogg",
        options: AUDIO_QUALITY,
        kind: ToolKind::Ffmpeg,
        reverse: Some("ogg-to-mp3"),
    },
    // -- Image (14) ---------------------------------------------------------
    Tool {
        id: "png-to-jpg",
        title: "PNG → JPG",
        description: "Flatten PNG into a small JPEG",
        category: Category::Image,
        input_formats: &["png"],
        output_format: "jpg",
        options: IMAGE_QUALITY,
        kind: ToolKind::Image,
        reverse: Some("jpg-to-png"),
    },
    Tool {
        id: "jpg-to-png",
        title: "JPG → PNG",
        description: "Convert JPEG to lossless PNG",
        category: Category::Image,
        input_formats: &["jpg", "jpeg"],
        output_format: "png",
        options: NO_OPTIONS,
        kind: ToolKind::Image,
        reverse: Some("png-to-jpg"),
    },
    Tool {
        id: "heic-to-jpg",
        title: "HEIC → JPG",
        description: "Open iPhone photos anywhere",
        category: Category::Image,
        input_formats: &["heic", "heif"],
        output_format: "jpg",
        options: IMAGE_QUALITY,
        kind: ToolKind::Image,
        reverse: None,
    },
    Tool {
        id: "webp-to-png",
        title: "WEBP → PNG",
        description: "Convert web images to PNG",
        category: Category::Image,
        input_formats: &["webp"],
        output_format: "png",
        options: NO_OPTIONS,
        kind: ToolKind::Image,
        reverse: Some("png-to-webp"),
    },
    Tool {
        id: "png-to-webp",
        title: "PNG → WEBP",
        description: "Shrink PNG for the web",
        category: Category::Image,
        input_formats: &["png"],
        output_format: "webp",
        options: IMAGE_QUALITY,
        kind: ToolKind::Image,
        reverse: Some("webp-to-png"),
    },
    Tool {
        id: "svg-to-png",
        title: "SVG → PNG",
        description: "Rasterize vector graphics",
        category: Category::Image,
        input_formats: &["svg"],
        output_format: "png",
        options: SVG_SIZE,
        kind: ToolKind::Image,
        reverse: None,
    },
    Tool {
        id: "psd-to-png",
        title: "PSD → PNG",
        description: "Flatten Photoshop files to PNG",
        category: Category::Image,
        input_formats: &["psd"],
        output_format: "png",
        options: NO_OPTIONS,
        kind: ToolKind::Image,
        reverse: None,
    },
    Tool {
        id: "png-to-ico",
        title: "PNG → ICO",
        description: "Turn an image into a Windows icon",
        category: Category::Image,
        input_formats: &["png"],
        output_format: "ico",
        options: ICO_SIZES,
        kind: ToolKind::Image,
        reverse: None,
    },
    Tool {
        id: "webp-to-jpg",
        title: "WEBP → JPG",
        description: "Convert web images to JPEG",
        category: Category::Image,
        input_formats: &["webp"],
        output_format: "jpg",
        options: IMAGE_QUALITY,
        kind: ToolKind::Image,
        reverse: Some("jpg-to-webp"),
    },
    Tool {
        id: "jpg-to-webp",
        title: "JPG → WEBP",
        description: "Shrink JPEG for the web",
        category: Category::Image,
        input_formats: &["jpg", "jpeg"],
        output_format: "webp",
        options: IMAGE_QUALITY,
        kind: ToolKind::Image,
        reverse: Some("webp-to-jpg"),
    },
    Tool {
        id: "heic-to-png",
        title: "HEIC → PNG",
        description: "Convert iPhone photos to PNG",
        category: Category::Image,
        input_formats: &["heic", "heif"],
        output_format: "png",
        options: NO_OPTIONS,
        kind: ToolKind::Image,
        reverse: None,
    },
    Tool {
        id: "avif-to-jpg",
        title: "AVIF → JPG",
        description: "Convert next-gen AVIF to JPEG",
        category: Category::Image,
        input_formats: &["avif"],
        output_format: "jpg",
        options: IMAGE_QUALITY,
        kind: ToolKind::Image,
        reverse: None,
    },
    Tool {
        id: "tiff-to-jpg",
        title: "TIFF → JPG",
        description: "Convert scanned TIFF images to JPEG",
        category: Category::Image,
        input_formats: &["tiff", "tif"],
        output_format: "jpg",
        options: IMAGE_QUALITY,
        kind: ToolKind::Image,
        reverse: None,
    },
    Tool {
        id: "bmp-to-png",
        title: "BMP → PNG",
        description: "Modernize bitmap images",
        category: Category::Image,
        input_formats: &["bmp"],
        output_format: "png",
        options: NO_OPTIONS,
        kind: ToolKind::Image,
        reverse: None,
    },
    // -- Documents (5) ------------------------------------------------------
    Tool {
        id: "jpg-to-pdf",
        title: "JPG → PDF",
        description: "Combine photos into a PDF document",
        category: Category::Documents,
        input_formats: &["jpg", "jpeg"],
        output_format: "pdf",
        options: PDF_PAGE,
        kind: ToolKind::Document,
        reverse: Some("pdf-to-jpg"),
    },
    Tool {
        id: "pdf-to-jpg",
        title: "PDF → JPG",
        description: "Export PDF pages as images",
        category: Category::Documents,
        input_formats: &["pdf"],
        output_format: "jpg",
        options: PDF_DPI,
        kind: ToolKind::Document,
        reverse: Some("jpg-to-pdf"),
    },
    Tool {
        id: "png-to-pdf",
        title: "PNG → PDF",
        description: "Combine PNG images into a PDF",
        category: Category::Documents,
        input_formats: &["png"],
        output_format: "pdf",
        options: PDF_PAGE,
        kind: ToolKind::Document,
        reverse: Some("pdf-to-png"),
    },
    Tool {
        id: "heic-to-pdf",
        title: "HEIC → PDF",
        description: "Turn iPhone photos into a PDF",
        category: Category::Documents,
        input_formats: &["heic", "heif"],
        output_format: "pdf",
        options: PDF_PAGE,
        kind: ToolKind::Document,
        reverse: None,
    },
    Tool {
        id: "pdf-to-png",
        title: "PDF → PNG",
        description: "Export PDF pages as PNG images",
        category: Category::Documents,
        input_formats: &["pdf"],
        output_format: "png",
        options: PDF_DPI,
        kind: ToolKind::Document,
        reverse: Some("png-to-pdf"),
    },
    // -- Editors (3) --------------------------------------------------------
    Tool {
        id: "video-editor",
        title: "Video editor",
        description: "Trim, crop, mute and reframe video",
        category: Category::Editors,
        input_formats: VIDEO_INPUTS,
        output_format: "mp4",
        options: VIDEO_EDITOR_OPTIONS,
        kind: ToolKind::Editor,
        reverse: None,
    },
    Tool {
        id: "audio-cropper",
        title: "Audio cropper",
        description: "Keep just the part of a track you need",
        category: Category::Editors,
        input_formats: AUDIO_INPUTS,
        output_format: "same",
        options: AUDIO_CROPPER_OPTIONS,
        kind: ToolKind::Editor,
        reverse: None,
    },
    Tool {
        id: "image-resizer",
        title: "Image resizer",
        description: "Scale, reframe and upscale images",
        category: Category::Editors,
        input_formats: RESIZER_INPUTS,
        output_format: "same",
        options: IMAGE_RESIZER_OPTIONS,
        kind: ToolKind::Editor,
        reverse: None,
    },
    // -- Utils (2) ----------------------------------------------------------
    Tool {
        id: "privacy-cleaner",
        title: "Privacy cleaner",
        description: "See what a file reveals, then strip it",
        category: Category::Utils,
        input_formats: CLEANER_INPUTS,
        output_format: "same",
        options: NO_OPTIONS,
        kind: ToolKind::Metadata,
        reverse: None,
    },
    Tool {
        id: "video-to-frames",
        title: "Video to frames",
        description: "Save video frames as images or a PDF",
        category: Category::Utils,
        input_formats: VIDEO_INPUTS,
        output_format: "jpg",
        options: FRAMES_OPTIONS,
        kind: ToolKind::Frames,
        reverse: None,
    },
];

// ---------------------------------------------------------------------------
// Registry API
// ---------------------------------------------------------------------------

/// All tools, in registry order.
pub fn tools() -> &'static [Tool] {
    TOOLS
}

/// Look up a tool by id.
pub fn find_tool(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.id == id)
}

/// All tools in a category, in registry order.
pub fn tools_by_category(category: Category) -> Vec<&'static Tool> {
    TOOLS.iter().filter(|t| t.category == category).collect()
}

/// Number of tools in a category.
pub fn count_by_category(category: Category) -> usize {
    TOOLS.iter().filter(|t| t.category == category).count()
}
