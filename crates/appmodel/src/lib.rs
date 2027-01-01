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

use formatshift_core::engine::{resolve_output_dir, Engine, EngineEvent, JobOutcome};
use formatshift_core::error::{Error, Result};
use formatshift_core::registry::{count_by_category, find_tool, tools, tools_by_category};
use formatshift_core::types::{option_default, Category, JobStatus, OptionValue, Options, Tool};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub mod update;

pub use update::UpdateState;

/// Runtimes a tool needs for the given option values (conversion-flow
/// gating): FFmpeg when the tool declares capabilities, the AI upscaler
/// when its "upscale" option is on. Empty = runs fully offline.
pub fn required_runtimes(tool: &Tool, options: &Options) -> Vec<RuntimeKind> {
    let mut needed = Vec::new();
    if !formatshift_core::runtime::required_caps(tool).is_empty() {
        needed.push(RuntimeKind::Ffmpeg);
    }
    let upscale = options
        .get("upscale")
        .and_then(|v| match v {
            OptionValue::Choice(c) => Some(c.as_str()),
            _ => None,
        })
        .unwrap_or("none");
    if upscale != "none" {
        needed.push(RuntimeKind::Upscaler);
    }
    needed
}

/// Displayable state of one job, folded from engine events.
#[derive(Debug, Clone)]
pub struct JobView {
    pub id: u64,
    pub tool_id: String,
    pub status: JobStatus,
    pub progress: f32,
    pub output: Option<PathBuf>,
    /// Output-folder fallback warning captured at submit time (issue #26).
    pub output_warning: Option<String>,
    pub error: Option<String>,
}

/// Which runtime a download dialog refers to (issue #17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    Ffmpeg,
    Upscaler,
}

/// Availability of one runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeStatus {
    Ready,
    Missing,
    Downloading,
    Failed,
}

/// Phase of the runtime download dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogPhase {
    Confirm,
    Progress,
    Error,
}

/// Background download handle: plain thread + shared state, no UI types.
struct DownloadTask {
    kind: RuntimeKind,
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<f32>>,
    result: Arc<Mutex<Option<Result<()>>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Recover a poisoned lock: a panicking download thread must not take down
/// the model.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// All client-side state a UI needs. No UI framework types anywhere.
pub struct AppModel {
    search: String,
    category: Option<Category>,
    selected: Option<String>,
    option_overrides: BTreeMap<String, Options>,
    jobs: BTreeMap<u64, JobView>,
    output_dir: Option<PathBuf>,
    /// Input files staged for the next submission (conversion-flow wiring).
    input_files: Vec<PathBuf>,
    /// Readable error from the last submission attempt.
    submit_error: Option<String>,
    ffmpeg_status: RuntimeStatus,
    upscaler_status: RuntimeStatus,
    dialog: Option<RuntimeKind>,
    /// Why the runtime dialog opened (issue #23): the capability reason
    /// from job-level gating, shown as muted text in the dialog.
    dialog_reason: Option<String>,
    download: Option<DownloadTask>,
    download_progress: f32,
    download_error: Option<String>,
    update_state: UpdateState,
    update_task: Option<update::UpdateTask>,
    /// Last update-check attempt, for periodic scheduling (issue #12
    /// follow-up). Instant keeps this crate UI-free and testable.
    last_update_check: Option<std::time::Instant>,
}

impl Default for AppModel {
    fn default() -> Self {
        Self::new()
    }
}

impl AppModel {
    pub fn new() -> Self {
        let mut model = AppModel {
            search: String::new(),
            category: None,
            selected: None,
            option_overrides: BTreeMap::new(),
            jobs: BTreeMap::new(),
            output_dir: None,
            input_files: Vec::new(),
            submit_error: None,
            ffmpeg_status: RuntimeStatus::Missing,
            upscaler_status: RuntimeStatus::Missing,
            dialog: None,
            dialog_reason: None,
            download: None,
            download_progress: 0.0,
            download_error: None,
            update_state: UpdateState::Idle,
            update_task: None,
            last_update_check: None,
        };
        model.refresh_runtime_status();
        model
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
        // Staged inputs belong to the previous tool's formats.
        self.input_files.clear();
        self.submit_error = None;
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

    // -- Conversion input staging (conversion-flow wiring) ------------------

    /// Stage input files for the next submission; clears any prior error.
    pub fn set_input_files(&mut self, files: Vec<PathBuf>) {
        self.input_files = files;
        self.submit_error = None;
    }

    pub fn input_files(&self) -> &[PathBuf] {
        &self.input_files
    }

    pub fn clear_input_files(&mut self) {
        self.input_files.clear();
    }

    pub fn submit_error(&self) -> Option<&str> {
        self.submit_error.as_deref()
    }

    /// Set a user-visible error message (picker failures, drop rejections).
    pub fn set_submit_error(&mut self, error: Option<String>) {
        self.submit_error = error;
    }

    /// Submit the staged files for the selected tool. On success the staged
    /// files are consumed; on failure they stay staged and the readable
    /// error is available via `submit_error`.
    pub fn submit_staged(&mut self, engine: &Engine) -> Result<u64> {
        let inputs = self.input_files.clone();
        match self.submit(engine, &inputs) {
            Ok(id) => {
                self.input_files.clear();
                self.submit_error = None;
                Ok(id)
            }
            Err(e) => {
                self.submit_error = Some(e.to_string());
                Err(e)
            }
        }
    }

    // -- Jobs ---------------------------------------------------------------

    /// Submit a job for the selected tool. One input uses `Engine::submit`;
    /// several use `submit_multi` (only image → PDF tools accept those —
    /// validation errors from core surface here unchanged).
    pub fn submit(&mut self, engine: &Engine, inputs: &[PathBuf]) -> Result<u64> {
        let tool = self
            .selected_tool()
            .ok_or_else(|| Error::InvalidInput("no tool selected".to_string()))?;
        if inputs.is_empty() {
            return Err(Error::InvalidInput("no input files".to_string()));
        }
        let options = self.options_for(tool);
        // Issue #26: resolve and validate the output folder here at
        // submit time — never during render — and keep any fallback
        // warning on the job view. The engine re-validates the resolved
        // folder deterministically, so the job lands where the warning
        // says.
        let (resolved_dir, warning) = resolve_output_dir(self.output_dir.as_deref(), tool)?;
        let id = if let [one] = inputs {
            engine.submit(tool.id, one, options, Some(&resolved_dir))?
        } else {
            engine.submit_multi(tool.id, inputs, options, Some(&resolved_dir))?
        };
        // Issue #28: a started conversion stops any in-flight updater
        // task — the repo rule forbids updater network activity during
        // an active job (the reverse transition of the entry guards in
        // check_for_updates/download_update).
        self.cancel_update();
        self.jobs.insert(
            id,
            JobView {
                id,
                tool_id: tool.id.to_string(),
                status: JobStatus::Queued,
                progress: 0.0,
                output: None,
                output_warning: warning,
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

    /// Newest-first job views, capped at `n` — the inspector's
    /// "Recent jobs" list (issue #27: the UI used to re-reverse the
    /// newest-first `jobs()` and show the oldest three).
    pub fn recent_jobs(&self, n: usize) -> Vec<&JobView> {
        self.jobs.values().rev().take(n).collect()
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

    // -- Runtime downloads (issue #17) --------------------------------------

    /// Refresh runtime availability from the environment. Cheap existence
    /// checks only — no capability probing.
    pub fn refresh_runtime_status(&mut self) {
        self.ffmpeg_status = if formatshift_core::runtime::any_ffmpeg_present() {
            RuntimeStatus::Ready
        } else {
            RuntimeStatus::Missing
        };
        self.upscaler_status = if formatshift_core::tools::upscale::discover().is_some() {
            RuntimeStatus::Ready
        } else {
            RuntimeStatus::Missing
        };
    }

    /// Refine the FFmpeg status from a background capability probe
    /// (issue #23): an existing binary is not necessarily a usable one.
    pub fn apply_ffmpeg_probe(&mut self, usable: bool) {
        self.ffmpeg_status = if usable {
            RuntimeStatus::Ready
        } else {
            RuntimeStatus::Missing
        };
    }

    pub fn runtime_status(&self, kind: RuntimeKind) -> RuntimeStatus {
        match kind {
            RuntimeKind::Ffmpeg => self.ffmpeg_status,
            RuntimeKind::Upscaler => self.upscaler_status,
        }
    }

    fn set_runtime_status(&mut self, kind: RuntimeKind, status: RuntimeStatus) {
        match kind {
            RuntimeKind::Ffmpeg => self.ffmpeg_status = status,
            RuntimeKind::Upscaler => self.upscaler_status = status,
        }
    }

    pub fn open_runtime_dialog(&mut self, kind: RuntimeKind) {
        self.dialog = Some(kind);
        self.download_error = None;
        self.dialog_reason = None;
    }

    /// Open the dialog with the capability reason that triggered it
    /// (issue #23 job-level gating).
    pub fn open_runtime_dialog_with_reason(&mut self, kind: RuntimeKind, reason: String) {
        self.open_runtime_dialog(kind);
        self.dialog_reason = Some(reason);
    }

    pub fn dialog_reason(&self) -> Option<&str> {
        self.dialog_reason.as_deref()
    }

    /// Close the dialog; an active download is cancelled first.
    pub fn close_runtime_dialog(&mut self) {
        self.cancel_download();
        self.dialog = None;
        self.download_error = None;
        self.dialog_reason = None;
    }

    pub fn runtime_dialog(&self) -> Option<RuntimeKind> {
        self.dialog
    }

    pub fn dialog_phase(&self) -> Option<DialogPhase> {
        self.dialog?;
        if self.download_error.is_some() {
            Some(DialogPhase::Error)
        } else if self.download.is_some() {
            Some(DialogPhase::Progress)
        } else {
            Some(DialogPhase::Confirm)
        }
    }

    pub fn download_progress(&self) -> f32 {
        self.download_progress
    }

    pub fn download_error(&self) -> Option<&str> {
        self.download_error.as_deref()
    }

    pub fn download_active(&self) -> bool {
        self.download.is_some()
    }

    /// Start the pinned runtime download on a background thread. The UI
    /// polls `poll_download` until `download_active()` returns false.
    pub fn begin_download(&mut self, kind: RuntimeKind) {
        if self.download.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(0f32));
        let result: Arc<Mutex<Option<Result<()>>>> = Arc::new(Mutex::new(None));
        let (cancel2, progress2, result2) = (
            Arc::clone(&cancel),
            Arc::clone(&progress),
            Arc::clone(&result),
        );
        let thread = std::thread::spawn(move || {
            let on_progress = |p: f32| {
                *lock_recover(&progress2) = p;
            };
            let res = match kind {
                RuntimeKind::Ffmpeg => formatshift_core::dl::install_ffmpeg(&cancel2, &on_progress),
                RuntimeKind::Upscaler => {
                    formatshift_core::dl::install_upscaler(&cancel2, &on_progress)
                }
            };
            *lock_recover(&result2) = Some(res);
        });
        self.download = Some(DownloadTask {
            kind,
            cancel,
            progress,
            result,
            thread: Some(thread),
        });
        self.download_progress = 0.0;
        self.download_error = None;
        self.set_runtime_status(kind, RuntimeStatus::Downloading);
        self.dialog = Some(kind);
    }

    /// Fold background download state into the model. Call periodically
    /// while `download_active()` is true.
    /// Fold a finished download into the state. Returns true exactly when
    /// an install completed successfully — the view uses that edge to
    /// re-probe runtime usability (issue #23).
    pub fn poll_download(&mut self) -> bool {
        let Some(task) = self.download.as_ref() else {
            return false;
        };
        self.download_progress = *lock_recover(&task.progress);
        if lock_recover(&task.result).is_none() {
            return false; // still running
        }
        let Some(task) = self.download.take() else {
            return false;
        };
        if let Some(handle) = task.thread {
            let _ = handle.join();
        }
        let outcome = lock_recover(&task.result).take();
        let Some(outcome) = outcome else {
            return false;
        };
        match outcome {
            Ok(()) => {
                self.set_runtime_status(task.kind, RuntimeStatus::Ready);
                self.download_progress = 1.0;
                self.dialog = None;
                self.dialog_reason = None;
                self.refresh_runtime_status();
                true
            }
            Err(Error::Cancelled) => {
                self.set_runtime_status(task.kind, RuntimeStatus::Missing);
                self.dialog = None;
                self.dialog_reason = None;
                false
            }
            Err(e) => {
                self.set_runtime_status(task.kind, RuntimeStatus::Failed);
                self.download_error = Some(e.to_string());
                false
            }
        }
    }

    /// Ask the background download to stop; `poll_download` folds the
    /// cancellation into the state.
    pub fn cancel_download(&mut self) {
        if let Some(task) = &self.download {
            task.cancel.store(true, Ordering::SeqCst);
        }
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

// -- UI preferences persistence (issue #20 items 3/7) ------------------------

/// Theme preference as plain data; the view maps it to its own theme enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePref {
    Dark,
    Light,
}

/// Persisted UI-only state (issue #20 item 7). The view holds the live
/// state; this crate only provides the UI-free load/save I/O.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiPrefs {
    pub theme: ThemePref,
    pub sidebar_collapsed: bool,
    /// Inspector width in px; clamped to 320–480 on load.
    pub inspector_width: f32,
    /// Check for app updates in the background (issue #12).
    pub auto_check_updates: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            theme: ThemePref::Dark,
            sidebar_collapsed: false,
            inspector_width: 400.0,
            auto_check_updates: true,
        }
    }
}

/// Platform config directory; None when the environment vars are absent.
fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("FormatShift"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|p| PathBuf::from(p).join("Library/Application Support/FormatShift"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|p| p.join("FormatShift"))
    }
}

fn prefs_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("ui-prefs.toml"))
}

/// Load prefs from the platform config dir. Defaults when the file is
/// missing, unreadable, or malformed — fail-safe, never panics.
pub fn load_ui_prefs() -> UiPrefs {
    prefs_path()
        .map(|p| load_ui_prefs_from(&p))
        .unwrap_or_default()
}

pub fn load_ui_prefs_from(path: &Path) -> UiPrefs {
    let Ok(text) = std::fs::read_to_string(path) else {
        return UiPrefs::default();
    };
    parse_ui_prefs(&text).unwrap_or_default()
}

/// Save prefs to the platform config dir. Best-effort for callers: a
/// failed save only means prefs don't survive the restart.
pub fn save_ui_prefs(prefs: &UiPrefs) -> std::io::Result<()> {
    match prefs_path() {
        Some(p) => save_ui_prefs_to(&p, prefs),
        None => Ok(()),
    }
}

pub fn save_ui_prefs_to(path: &Path, prefs: &UiPrefs) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, render_ui_prefs(prefs))
}

fn render_ui_prefs(prefs: &UiPrefs) -> String {
    let theme = match prefs.theme {
        ThemePref::Dark => "dark",
        ThemePref::Light => "light",
    };
    format!(
        "theme = \"{theme}\"\nsidebar_collapsed = {}\ninspector_width = {}\nauto_check_updates = {}\n",
        prefs.sidebar_collapsed, prefs.inspector_width, prefs.auto_check_updates
    )
}

// -- Converter picker data (maintainer request: from→to dropdowns) ----------

/// A tool counts as a format converter when it sits in one of the four
/// converter categories (Video/Audio/Image/Documents) — not Editors/Utils.
fn is_converter(category: Category) -> bool {
    !matches!(category, Category::Editors | Category::Utils)
}

/// Distinct input formats across the 48 format converters, sorted.
/// Drives the left (from) dropdown of the convert picker.
pub fn converter_input_formats() -> Vec<&'static str> {
    let mut formats: Vec<&'static str> = tools()
        .iter()
        .filter(|t| is_converter(t.category))
        .flat_map(|t| t.input_formats.iter().copied())
        .collect();
    formats.sort_unstable();
    formats.dedup();
    formats
}

/// Output formats valid for a given input format, as (output, tool_id)
/// pairs sorted by output — drives the right (to) dropdown, which
/// depends on the left selection.
pub fn converter_outputs(input: &str) -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = tools()
        .iter()
        .filter(|t| is_converter(t.category) && t.input_formats.contains(&input))
        .map(|t| (t.output_format, t.id))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Lenient parser for the TOML-shaped prefs file: unknown keys and
/// lines with invalid values are ignored; a file with no valid lines
/// yields None (callers fall back to defaults).
fn parse_ui_prefs(text: &str) -> Option<UiPrefs> {
    let mut prefs = UiPrefs::default();
    let mut seen_any = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches('"');
        match key {
            "theme" => match value {
                "dark" => prefs.theme = ThemePref::Dark,
                "light" => prefs.theme = ThemePref::Light,
                _ => continue,
            },
            "sidebar_collapsed" => match value {
                "true" => prefs.sidebar_collapsed = true,
                "false" => prefs.sidebar_collapsed = false,
                _ => continue,
            },
            "inspector_width" => {
                let Ok(w) = value.parse::<f32>() else {
                    continue;
                };
                prefs.inspector_width = w.clamp(320.0, 480.0);
            }
            "auto_check_updates" => match value {
                "true" => prefs.auto_check_updates = true,
                "false" => prefs.auto_check_updates = false,
                _ => continue,
            },
            _ => continue, // unknown key: forward-compatible ignore
        }
        seen_any = true;
    }
    if seen_any {
        Some(prefs)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_persists_output_fallback_warning() {
        // Issue #26: writability is validated at submit time. When the
        // requested folder is unwritable, the job falls back to the
        // default folder and the warning stays visible on the job view.
        let (engine, _events) = Engine::new(1);
        let mut model = AppModel::new();
        let unique = format!("formatshift-ow-{}", std::process::id());
        let blocker = std::env::temp_dir().join(format!("{unique}.log"));
        std::fs::write(&blocker, b"blocker").unwrap();
        // A file where a directory is expected: create_dir_all fails.
        let requested = blocker.join("child");
        let input = std::env::temp_dir().join(format!("{unique}.jpg"));
        std::fs::write(&input, b"not a real jpeg").unwrap();

        model.select_tool(Some("jpg-to-pdf"));
        model.set_output_dir(Some(requested));
        let id = model
            .submit(&engine, std::slice::from_ref(&input))
            .expect("submit falls back instead of failing");
        let warning = model
            .job(id)
            .and_then(|j| j.output_warning.as_deref())
            .unwrap_or("");
        assert!(warning.contains("not writable"), "warning: {warning}");

        let _ = std::fs::remove_file(&blocker);
        let _ = std::fs::remove_file(&input);
    }

    #[test]
    fn recent_jobs_returns_newest_first_capped() {
        let mut model = AppModel::new();
        for id in 1..=4 {
            model.jobs.insert(
                id,
                JobView {
                    id,
                    tool_id: "mp4-to-gif".to_string(),
                    status: JobStatus::Done,
                    progress: 1.0,
                    output: None,
                    output_warning: None,
                    error: None,
                },
            );
        }
        let recent: Vec<u64> = model.recent_jobs(3).iter().map(|j| j.id).collect();
        assert_eq!(recent, vec![4, 3, 2], "newest three, newest first");
        assert_eq!(model.recent_jobs(10).len(), 4, "cap above len returns all");
    }

    #[test]
    fn required_runtimes_match_tool_caps_and_upscale_option() {
        let ffmpeg_tool = find_tool("mov-to-mp4").unwrap();
        assert_eq!(
            required_runtimes(ffmpeg_tool, &Options::new()),
            vec![RuntimeKind::Ffmpeg]
        );

        // A tool with no declared capabilities and no upscale option needs
        // nothing; find one dynamically so the test tracks the registry.
        let offline = tools()
            .iter()
            .find(|t| {
                formatshift_core::runtime::required_caps(t).is_empty()
                    && !t.options.iter().any(|s| s.id() == "upscale")
            })
            .expect("some tool runs fully offline");
        assert!(required_runtimes(offline, &Options::new()).is_empty());

        // The upscale option adds the upscaler runtime on top.
        let resizer = find_tool("image-resizer").unwrap();
        let mut options = Options::new();
        options.insert("upscale".to_string(), OptionValue::Choice("2x".to_string()));
        assert!(required_runtimes(resizer, &options).contains(&RuntimeKind::Upscaler));
        assert!(!required_runtimes(resizer, &Options::new()).contains(&RuntimeKind::Upscaler));
    }

    #[test]
    fn submit_staged_validates_and_consumes_inputs() {
        let (engine, _rx) = Engine::new(1);
        let mut model = AppModel::new();

        // No tool selected: readable error, files stay staged.
        model.set_input_files(vec![PathBuf::from("a.mov")]);
        assert!(model.submit_staged(&engine).is_err());
        assert!(model.submit_error().is_some());

        // Switching tools clears staged inputs.
        model.select_tool(Some("mov-to-mp4"));
        assert!(model.input_files().is_empty());

        // Wrong extension for the tool.
        let dir = std::env::temp_dir();
        let bad = dir.join("formatshift-submit-test.txt");
        std::fs::write(&bad, b"x").unwrap();
        model.set_input_files(vec![bad.clone()]);
        assert!(model.submit_staged(&engine).is_err());
        assert!(model.submit_error().unwrap().contains("does not accept"));

        // Valid input: queued, consumed, no error.
        let tool = find_tool("mov-to-mp4").unwrap();
        let good = dir.join(format!("formatshift-submit-test.{}", tool.input_formats[0]));
        std::fs::write(&good, b"x").unwrap();
        model.set_input_files(vec![good.clone()]);
        let id = model.submit_staged(&engine).unwrap();
        assert!(model.input_files().is_empty());
        assert!(model.submit_error().is_none());
        assert_eq!(model.job(id).unwrap().status, JobStatus::Queued);
        engine.cancel(id);
        std::fs::remove_file(&bad).ok();
        std::fs::remove_file(&good).ok();
    }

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

        model.set_option(
            "mp4-to-gif",
            "width",
            OptionValue::Choice("720".to_string()),
        );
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
    fn runtime_dialog_state_machine() {
        let mut model = AppModel::new();
        assert_eq!(model.runtime_dialog(), None);
        assert_eq!(model.dialog_phase(), None);

        model.open_runtime_dialog(RuntimeKind::Ffmpeg);
        assert_eq!(model.runtime_dialog(), Some(RuntimeKind::Ffmpeg));
        assert_eq!(model.dialog_phase(), Some(DialogPhase::Confirm));

        model.close_runtime_dialog();
        assert_eq!(model.runtime_dialog(), None);
        assert!(!model.download_active());
    }

    #[test]
    fn poll_without_download_is_noop() {
        let mut model = AppModel::new();
        model.poll_download();
        assert!(!model.download_active());
        assert_eq!(model.download_progress(), 0.0);
        assert_eq!(model.download_error(), None);
    }

    #[test]
    fn ui_prefs_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "formatshift-prefs-roundtrip-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ui-prefs.toml");
        let prefs = UiPrefs {
            theme: ThemePref::Light,
            sidebar_collapsed: true,
            inspector_width: 444.0,
            auto_check_updates: false,
        };
        save_ui_prefs_to(&path, &prefs).unwrap();
        assert_eq!(load_ui_prefs_from(&path), prefs);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ui_prefs_missing_file_is_defaults() {
        let path = std::env::temp_dir().join(format!(
            "formatshift-prefs-missing-{}/nope.toml",
            std::process::id()
        ));
        assert_eq!(load_ui_prefs_from(&path), UiPrefs::default());
    }

    #[test]
    fn ui_prefs_malformed_lines_ignored_and_width_clamped() {
        let dir = std::env::temp_dir().join(format!(
            "formatshift-prefs-malformed-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ui-prefs.toml");
        std::fs::write(
            &path,
            "theme = \"blue\"\nsidebar_collapsed = maybe\ninspector_width = 9999\nunknown_key = 1\n",
        )
        .unwrap();
        let prefs = load_ui_prefs_from(&path);
        assert_eq!(prefs.theme, ThemePref::Dark);
        assert!(!prefs.sidebar_collapsed);
        assert_eq!(prefs.inspector_width, 480.0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ui_prefs_garbage_file_is_defaults() {
        let dir =
            std::env::temp_dir().join(format!("formatshift-prefs-garbage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ui-prefs.toml");
        std::fs::write(&path, "!!!\n???\n").unwrap();
        assert_eq!(load_ui_prefs_from(&path), UiPrefs::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn converter_inputs_are_sorted_distinct_and_cover_converters() {
        let inputs = converter_input_formats();
        assert!(inputs.contains(&"mp4"));
        assert!(inputs.contains(&"png"));
        assert!(inputs.contains(&"pdf"));
        assert!(inputs.contains(&"heic"));
        // Sorted and distinct.
        let mut sorted = inputs.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(inputs, sorted);
        // Editors/utils-only formats must not appear: every input must
        // belong to at least one converter-category tool.
        for input in &inputs {
            assert!(
                tools()
                    .iter()
                    .any(|t| is_converter(t.category) && t.input_formats.contains(input)),
                "input {input} has no converter"
            );
        }
    }

    #[test]
    fn converter_outputs_depend_on_input() {
        let mp4 = converter_outputs("mp4");
        let ids: Vec<&str> = mp4.iter().map(|(_, id)| *id).collect();
        assert!(ids.contains(&"mp4-to-gif"));
        assert!(ids.contains(&"mp4-to-mp3"));
        assert!(ids.contains(&"mp4-to-wav"));
        // flac output only exists from wav input, not mp4.
        assert!(!mp4.iter().any(|(out, _)| *out == "flac"));

        let png = converter_outputs("png");
        let png_ids: Vec<&str> = png.iter().map(|(_, id)| *id).collect();
        assert!(png_ids.contains(&"png-to-jpg"));
        assert!(png_ids.contains(&"png-to-webp"));
        assert!(png_ids.contains(&"png-to-ico"));
        assert!(png_ids.contains(&"png-to-pdf"));

        // Every returned pair must be a real converter accepting input.
        for (input, outputs) in [("mp4", mp4), ("png", png)] {
            for (output, tool_id) in outputs {
                let tool = find_tool(tool_id).expect("tool id from registry");
                assert!(is_converter(tool.category));
                assert!(tool.input_formats.contains(&input));
                assert_eq!(tool.output_format, output);
            }
        }

        // Unknown input yields no outputs.
        assert!(converter_outputs("xyz").is_empty());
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
        assert!(model.submit(&engine, std::slice::from_ref(&a)).is_err());

        // Multi-input on a single-input tool: core rejection surfaces.
        model.select_tool(Some("mp4-to-gif"));
        let err = model.submit(&engine, &[a.clone(), b.clone()]).unwrap_err();
        assert!(err.to_string().contains("one input per job"), "{err}");

        // Single input on a valid tool submits and records a queued job.
        model.select_tool(Some("jpg-to-pdf"));
        model.set_output_dir(Some(dir.clone()));
        let id = model
            .submit(&engine, std::slice::from_ref(&a))
            .expect("submit");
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
            job.error.as_deref().is_some_and(|e| e.contains("boom")),
            "unexpected error: {:?}",
            job.error
        );

        model.clear_finished();
        assert!(model.jobs().is_empty());

        engine.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
