//! UI-framework-free application model for FormatShift clients.
//!
//! This crate is the seam that keeps UI frameworks swappable (phase 6
//! decision): it depends only on `formatshift-core` and contains no UI
//! imports — structurally enforced by its dependency tree (guarded in CI).
//! Desktop views (GPUI today, anything tomorrow) and future mobile
//! clients (issue #11) all drive this same model: list tools, filter and
//! search them, hold option state, submit jobs, and fold engine events
//! into displayable job state.
//!
//! `crates/core` stays headless per issue #11; this crate adds only
//! client-side state, never conversion logic.

use formatshift_core::engine::{Engine, EngineEvent, JobOutcome};
use formatshift_core::error::{Error, Result};
use formatshift_core::registry::{count_by_category, find_tool, tools, tools_by_category};
use formatshift_core::types::{
    option_default, Category, JobStatus, OptionValue, Options, Tool,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Displayable state of one job, folded from engine events.
#[derive(Debug, Clone)]
pub struct JobView {
    pub id: u64,
    pub tool_id: String,
    pub status: JobStatus,
    pub progress: f32,
    pub output: Option<PathBuf>,
    pub error: Option<String>,
}

/// All client-side state a UI needs. No UI framework types anywhere.
pub struct AppModel {
    search: String,
    category: Option<Category>,
    selected: Option<String>,
    option_overrides: BTreeMap<String, Options>,
    jobs: BTreeMap<u64, JobView>,
    output_dir: Option<PathBuf>,
}

impl Default for AppModel {
    fn default() -> Self {
        Self::new()
    }
}

impl AppModel {
    pub fn new() -> Self {
        AppModel {
            search: String::new(),
            category: None,
            selected: None,
            option_overrides: BTreeMap::new(),
            jobs: BTreeMap::new(),
            output_dir: None,
        }
    }

    // -- Browsing ---------------------------------------------------------

    pub fn set_search(&mut self, query: &str) {
        self.search = query.to_string();
    }

    pub fn search(&self) -> &str {
        &self.search
    }

    /// `None` = "All tools".
    pub fn set_category(&mut self, category: Option<Category>) {
        self.category = category;
    }

    pub fn category(&self) -> Option<Category> {
        self.category
    }

    /// Tools visible under the current category + search filter.
    pub fn visible_tools(&self) -> Vec<&'static Tool> {
        let in_category: Vec<&'static Tool> = match self.category {
            Some(c) => tools_by_category(c),
            None => tools().iter().collect(),
        };
        in_category
            .into_iter()
            .filter(|t| matches_search(t, &self.search))
            .collect()
    }

    /// Sidebar counts per category (independent of the search filter).
    pub fn category_counts(&self) -> Vec<(Category, usize)> {
        Category::ALL
            .iter()
            .map(|c| (*c, count_by_category(*c)))
            .collect()
    }

    pub fn total_tool_count(&self) -> usize {
        tools().len()
    }

    // -- Selection + options ------------------------------------------------

    pub fn select_tool(&mut self, tool_id: Option<&str>) {
        self.selected = tool_id.map(str::to_string);
    }

    pub fn selected_tool(&self) -> Option<&'static Tool> {
        self.selected.as_deref().and_then(find_tool)
    }

    /// Effective options for a tool: registry defaults plus user overrides.
    pub fn options_for(&self, tool: &Tool) -> Options {
        let mut options = Options::new();
        for spec in tool.options {
            if let Some(default) = option_default(tool, spec.id()) {
                options.insert(spec.id().to_string(), default);
            }
        }
        if let Some(overrides) = self.option_overrides.get(tool.id) {
            for (k, v) in overrides {
                options.insert(k.clone(), v.clone());
            }
        }
        options
    }

    pub fn set_option(&mut self, tool_id: &str, key: &str, value: OptionValue) {
        self.option_overrides
            .entry(tool_id.to_string())
            .or_default()
            .insert(key.to_string(), value);
    }

    pub fn set_output_dir(&mut self, dir: Option<PathBuf>) {
        self.output_dir = dir;
    }

    pub fn output_dir(&self) -> Option<&PathBuf> {
        self.output_dir.as_ref()
    }

    // -- Jobs ---------------------------------------------------------------

    /// Submit a job for the selected tool. One input uses `Engine::submit`;
    /// several use `submit_multi` (only image → PDF tools accept those —
    /// validation errors from core surface here unchanged).
    pub fn submit(&mut self, engine: &Engine, inputs: &[PathBuf]) -> Result<u64> {
        let tool = self
            .selected_tool()
            .ok_or_else(|| Error::InvalidInput("no tool selected".to_string()))?;
        let options = self.options_for(tool);
        let output_dir = self.output_dir.clone();
        let id = match inputs {
            [] => return Err(Error::InvalidInput("no input files".to_string())),
            [one] => engine.submit(tool.id, one, options, output_dir.as_deref())?,
            many => engine.submit_multi(tool.id, many, options, output_dir.as_deref())?,
        };
        self.jobs.insert(
            id,
            JobView {
                id,
                tool_id: tool.id.to_string(),
                status: JobStatus::Queued,
                progress: 0.0,
                output: None,
                error: None,
            },
        );
        Ok(id)
    }

    /// Fold an engine event into the displayable job state.
    pub fn handle_event(&mut self, event: &EngineEvent) {
        match event {
            EngineEvent::Progress { job_id, fraction } => {
                if let Some(job) = self.jobs.get_mut(job_id) {
                    job.progress = *fraction;
                    if job.status == JobStatus::Queued {
                        job.status = JobStatus::Running;
                    }
                }
            }
            EngineEvent::Finished { job_id, outcome } => {
                if let Some(job) = self.jobs.get_mut(job_id) {
                    match outcome {
                        JobOutcome::Done(path) => {
                            job.status = JobStatus::Done;
                            job.progress = 1.0;
                            job.output = Some(path.clone());
                        }
                        JobOutcome::Cancelled => job.status = JobStatus::Cancelled,
                        JobOutcome::Failed(e) => {
                            job.status = JobStatus::Failed;
                            job.error = Some(e.to_string());
                        }
                    }
                }
            }
        }
    }

    /// Newest jobs first.
    pub fn jobs(&self) -> Vec<&JobView> {
        self.jobs.values().rev().collect()
    }

    /// One job by id.
    pub fn job(&self, id: u64) -> Option<&JobView> {
        self.jobs.get(&id)
    }

    pub fn clear_finished(&mut self) {
        self.jobs.retain(|_, j| {
            !matches!(
                j.status,
                JobStatus::Done | JobStatus::Failed | JobStatus::Cancelled
            )
        });
    }
}

/// Search matching: every whitespace-separated token of the query must
/// appear in the tool's searchable text (title, id, description, input and
/// output formats). Dashes in ids are treated as spaces so `mov to mp4`
/// matches `mov-to-mp4`.
fn matches_search(tool: &Tool, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let haystack = format!(
        "{} {} {} {} {}",
        tool.title,
        tool.id.replace('-', " "),
        tool.description,
        tool.input_formats.join(" "),
        tool.output_format
    )
    .to_lowercase();
    query
        .split_whitespace()
        .all(|token| haystack.contains(token))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_title_id_and_formats() {
        let mut model = AppModel::new();
        assert_eq!(model.visible_tools().len(), model.total_tool_count());

        model.set_search("mov to mp4");
        let found: Vec<&str> = model.visible_tools().iter().map(|t| t.id).collect();
        assert!(found.contains(&"mov-to-mp4"), "found: {found:?}");

        model.set_search("gif");
        let found: Vec<&str> = model.visible_tools().iter().map(|t| t.id).collect();
        assert!(found.contains(&"mp4-to-gif"), "found: {found:?}");
        assert!(!found.contains(&"wav-to-mp3"), "found: {found:?}");

        model.set_search("");
        assert_eq!(model.visible_tools().len(), model.total_tool_count());
    }

    #[test]
    fn category_filter_narrows_results() {
        let mut model = AppModel::new();
        model.set_category(Some(Category::Video));
        let visible = model.visible_tools();
        assert_eq!(visible.len(), 16, "video category count");
        assert!(visible.iter().all(|t| t.category == Category::Video));

        model.set_search("gif");
        let visible = model.visible_tools();
        assert!(visible.iter().all(|t| t.category == Category::Video));
        assert!(visible.iter().any(|t| t.id == "mp4-to-gif"));
    }

    #[test]
    fn options_default_then_override() {
        let mut model = AppModel::new();
        let tool = find_tool("mp4-to-gif").unwrap();
        let defaults = model.options_for(tool);
        assert_eq!(
            defaults.get("width"),
            Some(&OptionValue::Choice("480".to_string()))
        );

        model.set_option("mp4-to-gif", "width", OptionValue::Choice("720".to_string()));
        let options = model.options_for(tool);
        assert_eq!(
            options.get("width"),
            Some(&OptionValue::Choice("720".to_string()))
        );
        // Untouched options keep their defaults.
        assert_eq!(
            options.get("fps"),
            Some(&OptionValue::Choice("15".to_string()))
        );
    }

    #[test]
    fn submit_surfaces_core_validation() {
        let mut model = AppModel::new();
        let dir = std::env::temp_dir().join(format!("formatshift-appmodel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.jpg");
        let b = dir.join("b.jpg");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();

        let (engine, _events) = Engine::new(1);

        // No selection yet.
        assert!(model.submit(&engine, &[a.clone()]).is_err());

        // Multi-input on a single-input tool: core rejection surfaces.
        model.select_tool(Some("mp4-to-gif"));
        let err = model.submit(&engine, &[a.clone(), b.clone()]).unwrap_err();
        assert!(err.to_string().contains("one input per job"), "{err}");

        // Single input on a valid tool submits and records a queued job.
        model.select_tool(Some("jpg-to-pdf"));
        model.set_output_dir(Some(dir.clone()));
        let id = model.submit(&engine, &[a.clone()]).expect("submit");
        let job = model.job(id).unwrap();
        assert_eq!(job.status, JobStatus::Queued);

        // Events fold into displayable state.
        model.handle_event(&EngineEvent::Progress {
            job_id: id,
            fraction: 0.5,
        });
        let job = model.job(id).unwrap();
        assert_eq!(job.status, JobStatus::Running);
        assert!((job.progress - 0.5).abs() < 1e-6);

        model.handle_event(&EngineEvent::Finished {
            job_id: id,
            outcome: JobOutcome::Failed(Error::Internal("boom".to_string())),
        });
        let job = model.job(id).unwrap();
        assert_eq!(job.status, JobStatus::Failed);
        assert!(
            job.error.as_deref().map_or(false, |e| e.contains("boom")),
            "unexpected error: {:?}",
            job.error
        );

        model.clear_finished();
        assert!(model.jobs().is_empty());

        engine.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
