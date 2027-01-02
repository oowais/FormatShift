//! Core type definitions for FormatShift.
//!
//! Every tool in the app is a declarative [`Tool`] definition; the UI is
//! generated from these types. See `registry.rs` for the full inventory.

use crate::error::{Error, Result};
use crate::runtime::Capability;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Tool category, used for sidebar grouping and counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Video,
    Audio,
    Image,
    Documents,
    Editors,
    Utils,
}

impl Category {
    /// Display order for the sidebar / page sections.
    pub const ALL: [Category; 6] = [
        Category::Video,
        Category::Audio,
        Category::Image,
        Category::Documents,
        Category::Editors,
        Category::Utils,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Video => "Video",
            Category::Audio => "Audio",
            Category::Image => "Image",
            Category::Documents => "Documents",
            Category::Editors => "Editors",
            Category::Utils => "Utils",
        }
    }
}

/// How a tool executes its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Driven by an FFmpeg argument builder (video/audio converters).
    Ffmpeg,
    /// Driven by Rust image codecs (`image`, `libheif`, `resvg`, `psd` crates).
    Image,
    /// PDF assembly / rendering (`printpdf` / `pdfium-render`).
    Document,
    /// Interactive editor (video editor, audio cropper, image resizer).
    Editor,
    /// Metadata inspector / lossless stripper.
    Metadata,
    /// Video-to-frames extraction.
    Frames,
    /// AI upscale via the realesrgan-ncnn-vulkan binary.
    Upscale,
}

/// How an aspect-ratio change is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AspectMode {
    /// Cut the edges off to fill the target ratio.
    Crop,
    /// Fill the frame, blur the overflowing edges.
    Blur,
    /// Pad with solid bars (black for video, white for images).
    Bars,
}

impl AspectMode {
    pub fn label(self) -> &'static str {
        match self {
            AspectMode::Crop => "Cropped",
            AspectMode::Blur => "Blurred edges",
            AspectMode::Bars => "Bars",
        }
    }
}

/// A single option control, rendered by the UI from this definition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OptionSpec {
    /// Pill segmented control, e.g. Width: 320 / 480 / 720 / Same.
    Segmented {
        id: &'static str,
        label: &'static str,
        /// (value, label) pairs.
        choices: &'static [(&'static str, &'static str)],
        /// Must be one of the choice values.
        default: &'static str,
        /// Right-aligned hint text, e.g. "A good balance."
        hint: Option<&'static str>,
    },
    /// From / To time inputs; empty means "whole file".
    TextRange {
        id: &'static str,
        label: &'static str,
    },
    /// Single-line text input; empty means "auto"/unset.
    Text {
        id: &'static str,
        label: &'static str,
    },
    Slider {
        id: &'static str,
        label: &'static str,
        min: f64,
        max: f64,
        default: f64,
    },
    Toggle {
        id: &'static str,
        label: &'static str,
        default: bool,
    },
    /// Aspect-ratio picker with a fill mode (cropped / blurred / bars).
    AspectRatio {
        id: &'static str,
        label: &'static str,
        /// (value, label) pairs, e.g. ("16:9", "16:9").
        ratios: &'static [(&'static str, &'static str)],
        modes: &'static [AspectMode],
        default_ratio: &'static str,
        default_mode: AspectMode,
    },
    /// Free-form crop rectangle as fractions of the frame (0.0-1.0).
    /// Manipulated via drag handles in the editor workspace, not rendered
    /// as a standard detail-panel control.
    CropRect {
        id: &'static str,
        label: &'static str,
    },
}

impl OptionSpec {
    pub fn id(&self) -> &'static str {
        match self {
            OptionSpec::Segmented { id, .. }
            | OptionSpec::TextRange { id, .. }
            | OptionSpec::Text { id, .. }
            | OptionSpec::Slider { id, .. }
            | OptionSpec::Toggle { id, .. }
            | OptionSpec::AspectRatio { id, .. }
            | OptionSpec::CropRect { id, .. } => id,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            OptionSpec::Segmented { label, .. }
            | OptionSpec::TextRange { label, .. }
            | OptionSpec::Text { label, .. }
            | OptionSpec::Slider { label, .. }
            | OptionSpec::Toggle { label, .. }
            | OptionSpec::AspectRatio { label, .. }
            | OptionSpec::CropRect { label, .. } => label,
        }
    }
}

/// A declarative tool definition. The whole app is generated from these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tool {
    /// Stable identifier, e.g. "mp4-to-gif".
    pub id: &'static str,
    /// e.g. "MP4 → GIF".
    pub title: &'static str,
    /// One-line muted description shown on the card.
    pub description: &'static str,
    pub category: Category,
    /// Accepted input extensions, lowercase, no dot.
    pub input_formats: &'static [&'static str],
    /// Output extension, or the sentinel `"same"` meaning "keep the input
    /// format" (editors, privacy cleaner).
    pub output_format: &'static str,
    /// Option controls, in display order. Empty = drop file and convert.
    pub options: &'static [OptionSpec],
    pub kind: ToolKind,
    /// Id of the reverse tool, when one exists (e.g. mp4-to-gif ↔ gif-to-mp4).
    pub reverse: Option<&'static str>,
}

impl Tool {
    /// Whether this tool combines several inputs into one output.
    /// Currently only the image → PDF tools; every other tool takes
    /// exactly one input per job, so extra inputs would be silently
    /// ignored by its execution path.
    pub fn accepts_multi_input(&self) -> bool {
        matches!(self.id, "jpg-to-pdf" | "png-to-pdf" | "heic-to-pdf")
    }
}

/// A user-chosen option value, keyed by [`OptionSpec::id`].
#[derive(Debug, Clone, PartialEq)]
pub enum OptionValue {
    Text(String),
    Choice(String),
    Number(f64),
    Bool(bool),
    /// From / To for [`OptionSpec::TextRange`]; empty string = unset.
    Range {
        from: String,
        to: String,
    },
    /// Ratio + mode for [`OptionSpec::AspectRatio`].
    Aspect {
        ratio: String,
        mode: AspectMode,
    },
    /// Crop rectangle as fractions of the frame for [`OptionSpec::CropRect`].
    /// (x, y, width, height), each 0.0-1.0. Default is full frame (0,0,1,1).
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
}

/// All option values for a job, keyed by option id.
pub type Options = BTreeMap<String, OptionValue>;

/// Helpers for reading option values with the spec default as fallback.
/// Method names avoid collisions with `BTreeMap` inherent methods.
pub trait OptionsExt {
    fn choice(&self, id: &str, default: &str) -> String;
    fn number(&self, id: &str, default: f64) -> f64;
    fn flag(&self, id: &str, default: bool) -> bool;
    fn time_range(&self, id: &str) -> Option<(String, String)>;
    fn aspect(&self, id: &str) -> Option<(String, AspectMode)>;
    /// Crop rectangle as (x, y, w, h) fractions; None if unset (full frame).
    fn rect(&self, id: &str) -> Option<(f64, f64, f64, f64)>;
}

impl OptionsExt for Options {
    fn choice(&self, id: &str, default: &str) -> String {
        match self.get(id) {
            Some(OptionValue::Choice(v)) | Some(OptionValue::Text(v)) => v.clone(),
            _ => default.to_string(),
        }
    }

    fn number(&self, id: &str, default: f64) -> f64 {
        match self.get(id) {
            Some(OptionValue::Number(v)) => *v,
            _ => default,
        }
    }

    fn flag(&self, id: &str, default: bool) -> bool {
        match self.get(id) {
            Some(OptionValue::Bool(v)) => *v,
            _ => default,
        }
    }

    fn time_range(&self, id: &str) -> Option<(String, String)> {
        match self.get(id) {
            Some(OptionValue::Range { from, to }) => Some((from.clone(), to.clone())),
            _ => None,
        }
    }

    fn aspect(&self, id: &str) -> Option<(String, AspectMode)> {
        match self.get(id) {
            Some(OptionValue::Aspect { ratio, mode }) => Some((ratio.clone(), *mode)),
            _ => None,
        }
    }

    fn rect(&self, id: &str) -> Option<(f64, f64, f64, f64)> {
        match self.get(id) {
            Some(OptionValue::Rect { x, y, w, h }) => Some((*x, *y, *w, *h)),
            _ => None,
        }
    }
}

/// Returns the spec default for an option id, if the tool defines one.
pub fn option_default(tool: &Tool, id: &str) -> Option<OptionValue> {
    for spec in tool.options {
        if spec.id() != id {
            continue;
        }
        return Some(match spec {
            OptionSpec::Segmented { default, .. } => OptionValue::Choice((*default).to_string()),
            OptionSpec::TextRange { .. } => OptionValue::Range {
                from: String::new(),
                to: String::new(),
            },
            OptionSpec::Text { .. } => OptionValue::Text(String::new()),
            OptionSpec::Slider { default, .. } => OptionValue::Number(*default),
            OptionSpec::Toggle { default, .. } => OptionValue::Bool(*default),
            OptionSpec::AspectRatio {
                default_ratio,
                default_mode,
                ..
            } => OptionValue::Aspect {
                ratio: (*default_ratio).to_string(),
                mode: *default_mode,
            },
            OptionSpec::CropRect { .. } => OptionValue::Rect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
        });
    }
    None
}

/// Execution state of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// A single conversion job.
#[derive(Debug, Clone)]
pub struct Job {
    pub id: u64,
    pub tool_id: String,
    /// Primary input: the first of `inputs`. Single-input tools use this.
    pub input: PathBuf,
    /// All inputs of the job, in order. Single-input jobs have exactly one;
    /// multi-input tools (image → PDF) combine them into one output.
    pub inputs: Vec<PathBuf>,
    pub output: PathBuf,
    pub options: Options,
    /// Capabilities this job needs from the FFmpeg runtime, computed when
    /// the job is built (issue #23). Empty means "no job-level
    /// declaration" — resolvers fall back to the tool-level caps.
    pub caps: Vec<Capability>,
    pub status: JobStatus,
    /// 0.0 – 1.0.
    pub progress: f32,
    /// Readable error message when `status` is `Failed`.
    pub error: Option<String>,
}

impl Job {
    /// Single-input constructor; always valid.
    pub fn new(id: u64, tool_id: &str, input: PathBuf, output: PathBuf, options: Options) -> Self {
        Job {
            id,
            tool_id: tool_id.to_string(),
            inputs: vec![input.clone()],
            input,
            output,
            options,
            caps: vec![],
            status: JobStatus::Queued,
            progress: 0.0,
            error: None,
        }
    }

    /// Multi-input constructor. Rejects empty input lists — a job with no
    /// primary input would fail later in confusing ways.
    pub fn with_inputs(
        id: u64,
        tool_id: &str,
        inputs: Vec<PathBuf>,
        output: PathBuf,
        options: Options,
    ) -> Result<Self> {
        let input = inputs
            .first()
            .cloned()
            .ok_or_else(|| Error::InvalidInput("a job needs at least one input".to_string()))?;
        Ok(Job {
            id,
            tool_id: tool_id.to_string(),
            input,
            inputs,
            output,
            options,
            caps: vec![],
            status: JobStatus::Queued,
            progress: 0.0,
            error: None,
        })
    }
}

/// Progress update emitted by the engine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub job_id: u64,
    /// 0.0 – 1.0.
    pub fraction: f32,
    pub status: JobStatus,
}
