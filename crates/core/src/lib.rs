//! FormatShift core: tool registry and conversion engine.
//!
//! This crate contains all conversion logic and deliberately has no UI
//! imports. The desktop app (`formatshift-app`) depends on this crate.

pub mod registry;
pub mod types;

pub use registry::{count_by_category, find_tool, tools, tools_by_category, TOOLS};
pub use types::{
    option_default, AspectMode, Category, Job, JobStatus, OptionSpec, OptionValue, Options,
    OptionsExt, Progress, Tool, ToolKind,
};
