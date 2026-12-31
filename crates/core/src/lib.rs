//! FormatShift core: tool registry and conversion engine.
//!
//! This crate contains all conversion logic and deliberately has no UI
//! imports. The desktop app (`formatshift-app`) depends on this crate.

pub mod dl;
pub mod engine;
pub mod error;
pub mod ffmpeg;
pub mod registry;
pub mod runtime;
pub mod tools;
pub mod types;
pub mod update;

pub use engine::{
    build_job, default_output_dir, resolve_output_dir, unique_output_path, Engine, EngineEvent,
    JobOutcome,
};
pub use error::{Error, Result};
pub use registry::{count_by_category, find_tool, tools, tools_by_category, TOOLS};
pub use types::{
    option_default, AspectMode, Category, Job, JobStatus, OptionSpec, OptionValue, Options,
    OptionsExt, Progress, Tool, ToolKind,
};
