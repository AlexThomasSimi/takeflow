//! Takeflow — a Tauri v2 Rust shell over `takeflow-core`.
//!
//! The view is plain HTML/CSS/JS embedded from `ui/`; every command below only
//! marshals data between that view and the core crate, which owns all scanning,
//! planning, renaming and settings behaviour.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use takeflow_core::{
    config_dir, group_into_sessions, load_settings, preview_plan, probe_status, read_library, rename_with_plan, save_settings, NumberingScope, PlanOptions,
    ProbeStatus, Recording, RenamePlan, RenameReport, ScanResult, Session, Settings, SettingsPatch,
};
use tauri::{State, Window};

struct Library {
    settings: Settings,
    folder: Option<String>,
    recordings: Vec<Recording>,
    probe: ProbeStatus,
}

impl Library {
    fn load() -> Self {
        let settings = load_settings();
        let probe = probe_status(settings.ffprobe_path.as_deref());
        Self { folder: settings.folder.clone(), recordings: Vec::new(), probe, settings }
    }

    fn adopt(&mut self, result: &ScanResult) {
        self.folder = Some(result.folder.clone());
        self.recordings = result.recordings.clone();
        self.probe = result.probe.clone();
    }
}

struct AppState(Mutex<Library>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    settings: Settings,
    folder: Option<String>,
    probe: ProbeStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    settings: Settings,
    probe: ProbeStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RenameOutcome {
    error: Option<String>,
    report: Option<RenameReport>,
    library: Option<ScanResult>,
}

fn snapshot(state: &State<'_, AppState>) -> (Settings, Option<String>, Vec<Recording>) {
    let library = state.0.lock().expect("library state poisoned");
    (library.settings.clone(), library.folder.clone(), library.recordings.clone())
}

fn scan_now(folder: &str, ffprobe: Option<String>) -> Result<ScanResult, String> {
    read_library(Path::new(folder), ffprobe.as_deref(), true, &|_| {})
}

#[tauri::command]
fn bootstrap(state: State<'_, AppState>) -> Bootstrap {
    let library = state.0.lock().expect("library state poisoned");
    Bootstrap { settings: library.settings.clone(), folder: library.folder.clone(), probe: library.probe.clone() }
}

/// Session grouping for the current library, computed by the core crate.
#[tauri::command]
fn sessions(state: State<'_, AppState>, gap_minutes: u32) -> Vec<Session> {
    let (_, _, recordings) = snapshot(&state);
    group_into_sessions(&recordings, gap_minutes)
}

#[tauri::command]
async fn scan(state: State<'_, AppState>, folder: Option<String>) -> Result<ScanResult, String> {
    let (settings, current, _) = snapshot(&state);
    let target = folder.or(current).ok_or_else(|| "Choose a recording folder first.".to_string())?;
    let ffprobe = settings.ffprobe_path.clone();
    let path = target.clone();
    let result = tauri::async_runtime::spawn_blocking(move || scan_now(&path, ffprobe)).await.map_err(|error| error.to_string())??;
    state.0.lock().expect("library state poisoned").adopt(&result);
    Ok(result)
}

#[tauri::command]
fn preview(
    state: State<'_, AppState>,
    template: String,
    numbering: NumberingScope,
    gap_minutes: u32,
    only_paths: Option<Vec<String>>,
) -> Result<RenamePlan, String> {
    let (_, folder, recordings) = snapshot(&state);
    let folder = folder.ok_or_else(|| "Choose a recording folder first.".to_string())?;
    if recordings.is_empty() {
        return Err("No recordings to plan yet.".to_string());
    }
    preview_plan(Path::new(&folder), &recordings, &PlanOptions { template: &template, numbering, gap_minutes, only_paths })
}

#[tauri::command]
async fn rename_files(
    state: State<'_, AppState>,
    template: String,
    numbering: NumberingScope,
    gap_minutes: u32,
    only_paths: Option<Vec<String>>,
) -> Result<RenameOutcome, String> {
    let (settings, folder, recordings) = snapshot(&state);
    let folder = folder.ok_or_else(|| "Choose a recording folder first.".to_string())?;
    let ffprobe = settings.ffprobe_path.clone();

    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let options = PlanOptions { template: &template, numbering, gap_minutes, only_paths };
        match rename_with_plan(Path::new(&folder), &recordings, &options, true) {
            Ok((_plan, report)) => RenameOutcome { error: None, report: Some(report), library: scan_now(&folder, ffprobe).ok() },
            Err(error) => RenameOutcome { error: Some(error), report: None, library: None },
        }
    })
    .await
    .map_err(|error| error.to_string())?;

    if let Some(result) = &outcome.library {
        state.0.lock().expect("library state poisoned").adopt(result);
    }
    Ok(outcome)
}

#[tauri::command]
fn save_patch(state: State<'_, AppState>, patch: SettingsPatch) -> Result<SettingsView, String> {
    let next = save_settings(patch)?;
    let probe = probe_status(next.ffprobe_path.as_deref());
    {
        let mut library = state.0.lock().expect("library state poisoned");
        library.folder = next.folder.clone().or(library.folder.clone());
        library.settings = next.clone();
        library.probe = probe.clone();
    }
    Ok(SettingsView { settings: next, probe })
}

#[tauri::command]
async fn use_folder(state: State<'_, AppState>, path: String) -> Result<ScanResult, String> {
    let next = save_settings(SettingsPatch { folder: Some(path.clone()), ..Default::default() })?;
    let ffprobe = next.ffprobe_path.clone();
    {
        let mut library = state.0.lock().expect("library state poisoned");
        library.settings = next;
        library.folder = Some(path.clone());
    }
    let target = path.clone();
    let result = tauri::async_runtime::spawn_blocking(move || scan_now(&target, ffprobe)).await.map_err(|error| error.to_string())??;
    state.0.lock().expect("library state poisoned").adopt(&result);
    Ok(result)
}

#[tauri::command]
fn use_ffprobe(state: State<'_, AppState>, path: String) -> Result<SettingsView, String> {
    let next = save_settings(SettingsPatch { ffprobe_path: Some(path), ..Default::default() })?;
    let probe = probe_status(next.ffprobe_path.as_deref());
    {
        let mut library = state.0.lock().expect("library state poisoned");
        library.settings = next.clone();
        library.probe = probe.clone();
    }
    Ok(SettingsView { settings: next, probe })
}

fn mcp_executable() -> PathBuf {
    let directory = std::env::current_exe().ok().and_then(|path| path.parent().map(Path::to_path_buf)).unwrap_or_default();
    directory.join(if cfg!(windows) { "takeflow-mcp.exe" } else { "takeflow-mcp" })
}

#[tauri::command]
fn mcp_snippet() -> String {
    let command = mcp_executable().to_string_lossy().to_string();
    let data_dir = config_dir().to_string_lossy().to_string();
    let snippet = serde_json::json!({
        "mcpServers": {
            "takeflow": {
                "command": command,
                "args": [],
                "env": { "TAKEFLOW_CONFIG_DIR": data_dir }
            }
        }
    });
    serde_json::to_string_pretty(&snippet).unwrap_or_default()
}

#[tauri::command]
fn open_data_folder() -> Result<(), String> {
    let path = config_dir();
    std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(&path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
    }
    Ok(())
}

#[tauri::command]
fn window_action(window: Window, action: String) -> Result<bool, String> {
    match action.as_str() {
        "minimize" => window.minimize().map(|_| false).map_err(|e| e.to_string()),
        "close" => window.close().map(|_| false).map_err(|e| e.to_string()),
        "drag" => window.start_dragging().map(|_| false).map_err(|e| e.to_string()),
        "maximize" => {
            let maximized = window.is_maximized().map_err(|error| error.to_string())?;
            if maximized { window.unmaximize() } else { window.maximize() }.map_err(|error| error.to_string())?;
            Ok(!maximized)
        }
        other => Err(format!("Unknown window action: {other}")),
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState(Mutex::new(Library::load())))
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            sessions,
            scan,
            preview,
            rename_files,
            save_patch,
            use_folder,
            use_ffprobe,
            mcp_snippet,
            open_data_folder,
            window_action
        ])
        .run(tauri::generate_context!())
        .expect("Takeflow failed to start");
}
