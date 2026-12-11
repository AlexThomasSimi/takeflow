use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};
use takeflow_core::naming::{format_duration, format_fps};
use takeflow_core::{
    config_path, effective_gap, effective_numbering, effective_template, gap_choices_phrase, group_into_sessions, history_path, is_ffprobe_executable,
    is_gap_minutes, load_history_from, load_settings, preset_for, preview_plan, probe_status, read_library, rename_with_plan, save_history_to,
    save_settings_in_scope, undo_last_rename, video_extensions_phrase, NumberingScope, PlanOptions, ProbeStatus, Recording, SettingsPatch, SESSION_GROUPING,
};

// The version an agent sees in the handshake has to be the build it is actually
// talking to, so it comes from the crate rather than a hand-kept constant.
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

struct Cache {
    folder: PathBuf,
    recordings: Vec<Recording>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn text_result(text: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }] })
}

fn tool_error(text: impl Into<String>) -> Value {
    json!({
        "isError": true,
        "content": [{ "type": "text", "text": format!("Error: {}", text.into()) }]
    })
}

fn success(id: Option<Value>, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": result })
}

fn rpc_error(id: Option<Value>, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id.unwrap_or(Value::Null),
        "error": { "code": code, "message": message }
    })
}

fn settings_patch(args: &Value) -> SettingsPatch {
    SettingsPatch {
        folder: args.get("folder").and_then(Value::as_str).map(str::to_string),
        gap_minutes: args.get("gapMinutes").and_then(Value::as_u64).map(|value| value as u32),
        name_template: args.get("nameTemplate").and_then(Value::as_str).map(str::to_string),
        numbering: args.get("numbering").and_then(Value::as_str).and_then(|value| match value {
            "global" => Some(NumberingScope::Global),
            "session" => Some(NumberingScope::Session),
            _ => None,
        }),
        ffprobe_path: args.get("ffprobePath").and_then(Value::as_str).map(str::to_string),
        // Motion is the window's own preference; the server never sets it.
        ..Default::default()
    }
}

fn folder_from_args(args: &Value, explicit: bool) -> Result<PathBuf, String> {
    let configured = load_settings();
    if let Some(folder) = args.get("folder").and_then(Value::as_str) {
        return Ok(PathBuf::from(folder));
    }
    if explicit {
        return Err("A folder path is required.".to_string());
    }
    configured.folder.map(PathBuf::from).ok_or_else(|| "No recording folder is configured. Pass folder or set it with takeflow_set_settings.".to_string())
}

fn load_cache(folder: &Path, ffprobe_path: Option<&str>) -> Result<Cache, String> {
    {
        let cache = CACHE.lock().map_err(|_| "cache lock poisoned".to_string())?;
        if let Some(cached) = cache.as_ref() {
            if cached.folder == folder {
                return Ok(Cache { folder: cached.folder.clone(), recordings: cached.recordings.clone() });
            }
        }
    }
    let result = read_library(folder, ffprobe_path, true, &|_| {})?;
    let cached = Cache { folder: folder.to_path_buf(), recordings: result.recordings };
    let mut guard = CACHE.lock().map_err(|_| "cache lock poisoned".to_string())?;
    *guard = Some(Cache { folder: cached.folder.clone(), recordings: cached.recordings.clone() });
    Ok(cached)
}

fn describe_recording(recording: &Recording, index: usize) -> String {
    let media = recording.media.as_ref();
    let created = chrono::DateTime::from_timestamp_millis(recording.created_at_ms)
        .map(|value| value.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let video = media
        .map(|info| {
            format!(
                "{}x{} {} {}fps {}",
                info.width.map(|value| value.to_string()).unwrap_or_else(|| "?".into()),
                info.height.map(|value| value.to_string()).unwrap_or_else(|| "?".into()),
                info.codec.clone().unwrap_or_else(|| "?".into()),
                format_fps(info.fps),
                format_duration(info.duration_sec)
            )
        })
        .unwrap_or_else(|| "metadata unavailable".to_string());
    format!(
        "{}. {} | created {} | {} | {:.1} MB | app: {}",
        index,
        recording.file_name,
        created,
        video,
        recording.size_bytes as f64 / 1_048_576.0,
        recording.app.as_deref().unwrap_or("unidentified")
    )
}

fn selected_recordings(cache: &Cache, files: &Option<Vec<String>>) -> Result<Vec<Recording>, String> {
    match files {
        None => Ok(cache.recordings.clone()),
        Some(files) if files.is_empty() => Ok(cache.recordings.clone()),
        Some(files) => {
            let known: std::collections::HashSet<&str> = cache.recordings.iter().map(|recording| recording.file_name.as_str()).collect();
            let missing: Vec<&str> = files.iter().map(String::as_str).filter(|name| !known.contains(name)).collect();
            if !missing.is_empty() {
                return Err(format!("Not in the folder: {}", missing.join(", ")));
            }
            let wanted: std::collections::HashSet<&str> = files.iter().map(String::as_str).collect();
            Ok(cache.recordings.iter().filter(|recording| wanted.contains(recording.file_name.as_str())).cloned().collect())
        }
    }
}

fn tool_get_settings() -> Value {
    let settings = load_settings();
    let probe: ProbeStatus = probe_status(settings.ffprobe_path.as_deref());
    // The folder's preset decides the template, gap and numbering, exactly like
    // the window, so an agent's plan matches what the dialog would show.
    let folder = settings.folder.clone();
    let template = effective_template(&settings, folder.as_deref()).to_string();
    let gap = effective_gap(&settings, folder.as_deref());
    let numbering = effective_numbering(&settings, folder.as_deref());
    let names = folder.as_deref().and_then(|folder| preset_for(&settings, folder)).and_then(|preset| preset.name_template.as_deref());
    let scope = match (&folder, names) {
        (_, Some(_)) => "folder preset",
        (Some(_), None) => "global (no names saved for this folder)",
        (None, None) => "global",
    };
    text_result(format!(
        "version: {}\nfolder: {}\ngapMinutes: {}\nnameTemplate: {}\nglobalTemplate: {}\ntemplateScope: {}\nnumbering: {}\nffprobe: {}\nconfig: {}",
        SERVER_VERSION,
        folder.unwrap_or_else(|| "(not set)".to_string()),
        gap,
        template,
        settings.name_template,
        scope,
        match numbering {
            NumberingScope::Global => "global",
            NumberingScope::Session => "session",
        },
        match probe.path {
            Some(path) if probe.available => path,
            _ => format!("missing ({})", probe.error.unwrap_or_default()),
        },
        config_path().to_string_lossy()
    ))
}

fn tool_set_settings(args: &Value) -> Value {
    // The ffprobe path decides which program a scan runs, so it is both checked and
    // confirmed, unlike a template or a gap.
    if let Some(path) = args.get("ffprobePath").and_then(Value::as_str) {
        if !is_ffprobe_executable(Path::new(path)) {
            return tool_error("ffprobePath must point at an ffprobe executable (ffprobe or ffprobe.exe).");
        }
        if args.get("confirm").and_then(Value::as_bool) != Some(true) {
            return tool_error("Changing ffprobePath makes every scan run that program. Ask the user first, then pass confirm: true.");
        }
    }
    if let Some(template) = args.get("nameTemplate").and_then(Value::as_str) {
        if !template.contains("{n}") {
            return tool_error("nameTemplate must contain {n} so every take stays unique.");
        }
    }
    if let Some(gap) = args.get("gapMinutes").and_then(Value::as_u64) {
        if gap > u64::from(u32::MAX) || !is_gap_minutes(gap as u32) {
            return tool_error(format!("gapMinutes must be one of {}.", gap_choices_phrase()));
        }
    }

    // A folder named in the call owns the gap and numbering it sets, exactly as
    // if the chips were clicked with that folder open. The template stays global,
    // which is where the MCP server has always put it.
    let scope = args.get("folder").and_then(Value::as_str).map(str::to_string).filter(|folder| !folder.trim().is_empty());
    match save_settings_in_scope(settings_patch(args), scope.as_deref()) {
        Ok(settings) => {
            if let Ok(mut cache) = CACHE.lock() {
                *cache = None;
            }
            let in_effect = effective_template(&settings, settings.folder.as_deref()).to_string();
            let gap = effective_gap(&settings, settings.folder.as_deref());
            let numbering = effective_numbering(&settings, settings.folder.as_deref());
            let saved_for = match scope.as_deref() {
                Some(folder) => format!(" (gap and numbering saved for {folder})"),
                None => String::new(),
            };
            text_result(format!(
                "Saved. folder={} gapMinutes={} globalTemplate={} inEffect={} numbering={}{}",
                settings.folder.clone().unwrap_or_else(|| "(not set)".to_string()),
                gap,
                settings.name_template,
                in_effect,
                match numbering {
                    NumberingScope::Global => "global",
                    NumberingScope::Session => "session",
                },
                saved_for
            ))
        }
        Err(error) => tool_error(error),
    }
}

fn tool_scan(args: &Value) -> Value {
    let settings = load_settings();
    let folder = match folder_from_args(args, false) {
        Ok(folder) => folder,
        Err(error) => return tool_error(error),
    };
    let gap = args.get("gapMinutes").and_then(Value::as_u64).map(|value| value as u32).unwrap_or_else(|| effective_gap(&settings, folder.to_str()));
    if !is_gap_minutes(gap) {
        return tool_error(format!("gapMinutes must be one of {}.", gap_choices_phrase()));
    }

    let result = match read_library(&folder, settings.ffprobe_path.as_deref(), true, &|_| {}) {
        Ok(result) => result,
        Err(error) => return tool_error(error),
    };
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some(Cache { folder: folder.clone(), recordings: result.recordings.clone() });
    }

    let sessions = group_into_sessions(&result.recordings, gap);
    let include_recordings = args.get("includeRecordings").and_then(Value::as_bool).unwrap_or(false);

    let mut lines = vec![
        format!("folder: {}", result.folder),
        format!("videos: {} ({} non-video entries skipped)", result.recordings.len(), result.skipped_files),
        format!("sessions: {} (gap {} min)", sessions.len(), gap),
        format!(
            "apps: {}",
            takeflow_core::group_by_app(&result.recordings)
                .iter()
                .map(|group| format!("{} ({})", group.name, group.recordings.len()))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        format!("ffprobe: {}", result.probe.path.clone().filter(|_| result.probe.available).unwrap_or_else(|| "missing".to_string())),
    ];

    for session in &sessions {
        let start = chrono::DateTime::from_timestamp_millis(session.start_ms).map(|value| value.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
        let end = chrono::DateTime::from_timestamp_millis(session.end_ms).map(|value| value.format("%H:%M:%S").to_string()).unwrap_or_default();
        let name = match &session.title {
            Some(title) => format!("Session {} · {title}", session.index + 1),
            None => format!("Session {}", session.index + 1),
        };
        lines.push(String::new());
        lines.push(format!("{name} | {} -> {} UTC | {} takes", start, end, session.recordings.len()));
        if include_recordings {
            for (index, recording) in session.recordings.iter().enumerate() {
                lines.push(describe_recording(recording, index + 1));
            }
        } else {
            let first = session.recordings.first().map(|recording| recording.file_name.clone()).unwrap_or_default();
            let last = session.recordings.last().map(|recording| recording.file_name.clone()).unwrap_or_default();
            lines.push(if session.recordings.len() > 1 { format!("  {} … {}", first, last) } else { format!("  {}", first) });
        }
    }

    text_result(lines.join("\n"))
}

fn tool_preview(args: &Value) -> Value {
    let settings = load_settings();
    let folder = match folder_from_args(args, false) {
        Ok(folder) => folder,
        Err(error) => return tool_error(error),
    };
    let cache = match load_cache(&folder, settings.ffprobe_path.as_deref()) {
        Ok(cache) => cache,
        Err(error) => return tool_error(error),
    };
    let files: Option<Vec<String>> =
        args.get("files").and_then(Value::as_array).map(|values| values.iter().filter_map(|value| value.as_str().map(str::to_string)).collect());
    let recordings = match selected_recordings(&cache, &files) {
        Ok(recordings) => recordings,
        Err(error) => return tool_error(error),
    };
    let gap = args.get("gapMinutes").and_then(Value::as_u64).map(|value| value as u32).unwrap_or_else(|| effective_gap(&settings, folder.to_str()));
    // An explicit nameTemplate wins; otherwise the folder's preset, then the global one.
    let template = args.get("nameTemplate").and_then(Value::as_str).unwrap_or_else(|| effective_template(&settings, folder.to_str()));
    let numbering = args
        .get("numbering")
        .and_then(Value::as_str)
        .map(|value| if value == "session" { NumberingScope::Session } else { NumberingScope::Global })
        .unwrap_or_else(|| effective_numbering(&settings, folder.to_str()));

    let plan = match preview_plan(&folder, &recordings, &PlanOptions { template, numbering, gap_minutes: gap, only_paths: None }) {
        Ok(plan) => plan,
        Err(error) => return tool_error(error),
    };

    let mut lines: Vec<String> = plan
        .entries
        .iter()
        .map(|entry| {
            let flag = match entry.conflict {
                takeflow_core::PlanConflict::None => "ok".to_string(),
                takeflow_core::PlanConflict::Unchanged => "unchanged".to_string(),
                other => format!("{:?}{}", other, entry.detail.as_ref().map(|detail| format!(": {}", detail)).unwrap_or_default()).to_lowercase(),
            };
            format!("{} -> {} [{}]", entry.from, entry.to, flag)
        })
        .collect();
    lines.push(String::new());
    lines.push(format!("{} file(s) planned, {} conflict(s), template \"{}\".", plan.entries.len(), plan.conflicts, plan.template));
    lines.push("Nothing has been renamed yet.".to_string());
    text_result(lines.join("\n"))
}

fn tool_rename(args: &Value) -> Value {
    if args.get("confirm").and_then(Value::as_bool) != Some(true) {
        return tool_error("Renaming requires confirm: true after the user agrees.");
    }

    let settings = load_settings();
    let folder = match folder_from_args(args, false) {
        Ok(folder) => folder,
        Err(error) => return tool_error(error),
    };
    let cache = match load_cache(&folder, settings.ffprobe_path.as_deref()) {
        Ok(cache) => cache,
        Err(error) => return tool_error(error),
    };
    let files: Option<Vec<String>> =
        args.get("files").and_then(Value::as_array).map(|values| values.iter().filter_map(|value| value.as_str().map(str::to_string)).collect());
    let recordings = match selected_recordings(&cache, &files) {
        Ok(recordings) => recordings,
        Err(error) => return tool_error(error),
    };
    let gap = args.get("gapMinutes").and_then(Value::as_u64).map(|value| value as u32).unwrap_or_else(|| effective_gap(&settings, folder.to_str()));
    // The rename has to use the same template the window would for this folder.
    let template = args.get("nameTemplate").and_then(Value::as_str).unwrap_or_else(|| effective_template(&settings, folder.to_str()));
    let numbering = args
        .get("numbering")
        .and_then(Value::as_str)
        .map(|value| if value == "session" { NumberingScope::Session } else { NumberingScope::Global })
        .unwrap_or_else(|| effective_numbering(&settings, folder.to_str()));

    let only_paths: Vec<String> = recordings.iter().map(|recording| recording.path.clone()).collect();
    let outcome = rename_with_plan(&folder, &recordings, &PlanOptions { template, numbering, gap_minutes: gap, only_paths: Some(only_paths) }, true);

    match outcome {
        Ok((plan, report)) => {
            if let Ok(mut cache) = CACHE.lock() {
                *cache = None;
            }
            let mut lines: Vec<String> = report.renamed.iter().map(|entry| format!("{} -> {}", entry.from, entry.to)).collect();
            // Record what moved, so an agent's rename can be walked back with
            // takeflow_undo exactly as the window's can.
            if let Err(error) = save_history_to(&history_path(), &folder, &report) {
                lines.push(format!("WARNING: the rename happened but undo was not recorded: {error}"));
            }
            for failure in &report.failed {
                lines.push(format!("FAILED {}: {}", failure.file_name, failure.error));
            }
            lines.push(String::new());
            lines.push(format!(
                "{} renamed, {} failed, {} unchanged ({} ms).",
                report.renamed.len(),
                report.failed.len(),
                report.unchanged,
                report.duration_ms
            ));
            lines.push(format!("plan conflicts: {}", plan.conflicts));
            text_result(lines.join("\n"))
        }
        Err(error) => tool_error(error),
    }
}

fn tool_history() -> Value {
    let history = load_history_from(&history_path());
    if history.is_empty() {
        return text_result("No renames have been recorded, so there is nothing to undo.");
    }

    let mut lines = vec![format!("{} recorded rename(s), newest last:", history.runs.len())];
    for (index, run) in history.runs.iter().enumerate() {
        let when = chrono::DateTime::from_timestamp_millis(run.finished_at_ms)
            .map(|value| value.format("%Y-%m-%d %H:%M:%S UTC").to_string())
            .unwrap_or_else(|| "unknown".to_string());
        lines.push(format!("{}. {} · {} file(s) · {when}", index + 1, run.folder, run.pairs.len()));
    }
    lines.push(String::new());
    lines.push("The newest run is what takeflow_undo restores.".to_string());
    text_result(lines.join("\n"))
}

fn tool_undo(args: &Value) -> Value {
    if args.get("confirm").and_then(Value::as_bool) != Some(true) {
        return tool_error("Undoing a rename requires confirm: true after the user agrees.");
    }

    match undo_last_rename(true) {
        Ok(report) => {
            if let Ok(mut cache) = CACHE.lock() {
                *cache = None;
            }
            let mut lines: Vec<String> = report.renamed.iter().map(|pair| format!("{} -> {}", pair.from, pair.to)).collect();
            for failure in &report.failed {
                lines.push(format!("FAILED {}: {}", failure.file_name, failure.error));
            }
            lines.push(String::new());
            lines.push(format!("{} restored, {} failed ({} ms).", report.renamed.len(), report.failed.len(), report.duration_ms));
            text_result(lines.join("\n"))
        }
        Err(error) => tool_error(error),
    }
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "takeflow_get_settings",
            "title": "Get Takeflow settings",
            "description": "Read the configured recording folder, session gap, name template and ffprobe status.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "takeflow_set_settings",
            "title": "Update Takeflow settings",
            "description": format!(
                "Persist the recording folder, session gap ({} minutes), the global name template such as \"{{n}} - {{fps}}fps\", or numbering scope. A gap or numbering saved with a folder goes into that folder's preset, so other folders keep their own; a folder with its own template keeps it.",
                gap_choices_phrase()
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": "Absolute path to the recordings folder." },
                    "gapMinutes": { "type": "number", "description": format!("Session gap in minutes: {}. Saved for `folder` when one is given, otherwise globally.", gap_choices_phrase()) },
                    "nameTemplate": { "type": "string", "description": "Tokens: {n} {nn} {fps} {duration} {resolution} {codec} {date} {time} {session} {app} {title}" },
                    "numbering": {
                        "type": "string",
                        "enum": ["global", "session"],
                        "description": "Where the counter runs: across the folder, or restarting per session. Saved like gapMinutes."
                    },
                    "ffprobePath": {
                        "type": "string",
                        "description": "Absolute path to an ffprobe executable. It must be named ffprobe or ffprobe.exe, and changing it needs confirm: true because every scan runs it."
                    },
                    "confirm": {
                        "type": "boolean",
                        "description": "Must be true to change ffprobePath: the user agreed that program will be run."
                    }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "takeflow_scan",
            "title": "Scan recordings",
            "description": format!(
                "List video files ({}) in the recording folder and its subfolders, grouped into {}, plus the detected game or app of every take. Read-only.",
                video_extensions_phrase(),
                SESSION_GROUPING
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": "Scan this folder instead of the configured one." },
                    "gapMinutes": { "type": "number", "description": "Override the session gap for this scan." },
                    "includeRecordings": { "type": "boolean", "description": "Include every file name (default false)." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "takeflow_preview_rename",
            "title": "Preview rename",
            "description": "Show the exact old -> new file names for a template without touching anything. Reports existing-name and duplicate conflicts. Uses the folder's own template when it has one, otherwise the global template.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "nameTemplate": { "type": "string" },
                    "numbering": { "type": "string", "enum": ["global", "session"] },
                    "gapMinutes": { "type": "number" },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Only plan these file names." }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "takeflow_rename",
            "title": "Rename recordings",
            "description": "Rename recordings using temporary filenames so nothing is overwritten. Requires confirm: true and refuses to run while conflicts exist. Video contents are never modified. Uses the folder's own template when it has one, otherwise the global template.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "nameTemplate": { "type": "string" },
                    "numbering": { "type": "string", "enum": ["global", "session"] },
                    "gapMinutes": { "type": "number" },
                    "files": { "type": "array", "items": { "type": "string" } },
                    "confirm": { "type": "boolean", "const": true, "description": "Must be true: the user agreed to this exact rename." }
                },
                "required": ["confirm"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "takeflow_history",
            "title": "Rename history",
            "description": "List the renames that can still be undone, newest last, with the folder each ran in. Read-only.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "takeflow_undo",
            "title": "Undo the last rename",
            "description": "Put back the names the newest recorded rename moved, all or nothing. Refuses if a renamed file is gone or an original name has been taken again. Requires confirm: true and the user's agreement.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "confirm": { "type": "boolean", "const": true, "description": "Must be true: the user agreed to undo that rename." }
                },
                "required": ["confirm"],
                "additionalProperties": false
            }
        }),
    ]
}

fn handle_tool_call(id: Option<Value>, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return rpc_error(id, -32602, "tools/call requires a tool name");
    };
    let empty = json!({});
    let args = params.get("arguments").unwrap_or(&empty);

    let result = match name {
        "takeflow_get_settings" => tool_get_settings(),
        "takeflow_set_settings" => tool_set_settings(args),
        "takeflow_scan" => tool_scan(args),
        "takeflow_preview_rename" => tool_preview(args),
        "takeflow_rename" => tool_rename(args),
        "takeflow_history" => tool_history(),
        "takeflow_undo" => tool_undo(args),
        other => return rpc_error(id, -32602, &format!("Unknown tool: {other}")),
    };
    success(id, result)
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut writer = stdout.lock();

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let message: Value = match serde_json::from_str(trimmed) {
            Ok(message) => message,
            Err(_) => {
                let response = rpc_error(None, -32700, "Parse error");
                let _ = writeln!(writer, "{}", response);
                let _ = writer.flush();
                continue;
            }
        };

        let id = message.get("id").cloned();
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            continue;
        };
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));

        let response = match method {
            "initialize" => Some(success(
                id,
                json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "takeflow", "version": SERVER_VERSION },
                    "instructions": "Takeflow organizes recordings from any recorder — OBS, ShadowPlay, Medal, Outplayed and others. Scanning and renaming never modify video contents. Always preview a rename with takeflow_preview_rename, show the user the resulting names, and only call takeflow_rename with confirm: true after they agree."
                }),
            )),
            "notifications/initialized" | "notifications/cancelled" => None,
            "ping" => Some(success(id, json!({}))),
            "tools/list" => Some(success(id, json!({ "tools": tool_definitions() }))),
            "tools/call" => Some(handle_tool_call(id, &params)),
            other => {
                if id.is_some() {
                    Some(rpc_error(id, -32601, &format!("Method not found: {other}")))
                } else {
                    None
                }
            }
        };

        if let Some(response) = response {
            if writeln!(writer, "{}", response).is_err() {
                break;
            }
            let _ = writer.flush();
        }
    }
}
