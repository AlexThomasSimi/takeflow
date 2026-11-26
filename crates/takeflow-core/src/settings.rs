use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::model::{is_gap_minutes, NamePreset, NumberingScope, Settings, DEFAULT_TEMPLATE};

pub fn config_dir() -> PathBuf {
    normalize_separators(raw_config_dir())
}

/// Windows takes `/` and `\` in the same path, so a `TAKEFLOW_CONFIG_DIR` or
/// `APPDATA` written with forward slashes used to produce paths like
/// `F:/clips\config.json` — readable, but not something to paste into a report.
/// One separator per platform keeps every place that shows the config path —
/// the settings file, the About card's diagnostics, the MCP env — consistent.
fn normalize_separators(dir: PathBuf) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(dir.to_string_lossy().replace('/', "\\"))
    } else {
        dir
    }
}

fn raw_config_dir() -> PathBuf {
    if let Some(dir) = env::var_os("TAKEFLOW_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(windows) {
        if let Some(appdata) = env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("Takeflow");
        }
    }
    if cfg!(target_os = "macos") {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home).join("Library").join("Application Support").join("Takeflow");
        }
    }
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("takeflow")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsPatch {
    pub folder: Option<String>,
    pub gap_minutes: Option<u32>,
    pub name_template: Option<String>,
    pub numbering: Option<NumberingScope>,
    pub ffprobe_path: Option<String>,
    pub reduce_motion: Option<bool>,
}

pub fn normalize(mut settings: Settings) -> Settings {
    if settings.folder.as_ref().map(|folder| folder.trim().is_empty()).unwrap_or(false) {
        settings.folder = None;
    }
    if !is_gap_minutes(settings.gap_minutes) {
        settings.gap_minutes = 15;
    }
    if !settings.name_template.contains("{n}") {
        settings.name_template = DEFAULT_TEMPLATE.to_string();
    }
    if settings.ffprobe_path.as_ref().map(|path| path.trim().is_empty()).unwrap_or(false) {
        settings.ffprobe_path = None;
    }
    // A preset that cannot render a unique name would break renaming for one
    // folder only, so drop it and let that folder fall back to the global one.
    settings.presets.retain(|key, preset| !key.trim().is_empty() && preset.name_template.contains("{n}"));
    settings
}

/// Two spellings of the same folder must be one preset: no trailing separator,
/// and no case on Windows, where the filesystem has none either.
pub fn folder_key(folder: &str) -> String {
    let trimmed = folder.trim().trim_end_matches(['/', '\\']);
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed.to_string()
    }
}

pub fn preset_for<'a>(settings: &'a Settings, folder: &str) -> Option<&'a NamePreset> {
    settings.presets.get(&folder_key(folder))
}

/// The template a rename in `folder` has to use: the folder's own preset when it
/// has one, otherwise the global template.
pub fn effective_template<'a>(settings: &'a Settings, folder: Option<&str>) -> &'a str {
    folder.and_then(|folder| preset_for(settings, folder)).map(|preset| preset.name_template.as_str()).unwrap_or(settings.name_template.as_str())
}

/// Adds, replaces, or (with `None`) removes the preset for a folder. A template
/// without `{n}` is refused rather than stored, because it cannot name more than
/// one take.
pub fn with_preset(mut settings: Settings, folder: &str, template: Option<&str>) -> Settings {
    let key = folder_key(folder);
    if key.is_empty() {
        return settings;
    }
    match template {
        Some(template) if template.contains("{n}") => {
            settings.presets.insert(key, NamePreset { name_template: template.to_string() });
        }
        Some(_) => {}
        None => {
            settings.presets.remove(&key);
        }
    }
    settings
}

/// Persists a preset change for one folder and returns the settings as saved.
pub fn save_preset(folder: &str, template: Option<&str>) -> Result<Settings, String> {
    let next = with_preset(load_settings(), folder, template);
    save_to(&config_path(), &next)?;
    Ok(next)
}

pub fn apply_patch(mut settings: Settings, patch: SettingsPatch) -> Settings {
    if let Some(folder) = patch.folder {
        settings.folder = if folder.trim().is_empty() { None } else { Some(folder) };
    }
    if let Some(gap) = patch.gap_minutes {
        if is_gap_minutes(gap) {
            settings.gap_minutes = gap;
        }
    }
    if let Some(template) = patch.name_template {
        if template.contains("{n}") {
            settings.name_template = template;
        }
    }
    if let Some(numbering) = patch.numbering {
        settings.numbering = numbering;
    }
    if let Some(ffprobe) = patch.ffprobe_path {
        settings.ffprobe_path = if ffprobe.trim().is_empty() { None } else { Some(ffprobe) };
    }
    if let Some(reduce) = patch.reduce_motion {
        settings.reduce_motion = reduce;
    }
    normalize(settings)
}

fn read_settings(path: &Path) -> Result<Settings, String> {
    let raw = fs::read_to_string(path).map_err(|error| error.to_string())?;
    serde_json::from_str::<Settings>(&raw).map(normalize).map_err(|error| error.to_string())
}

pub fn load_from(path: &Path) -> Option<Settings> {
    read_settings(path).ok()
}

/// A settings file as the app found it. `problem` is set only when a file is
/// there but cannot be used, which the window has to say out loud: opening on
/// defaults in silence looks exactly like settings that were never saved.
pub struct LoadedSettings {
    pub settings: Settings,
    pub problem: Option<String>,
}

pub fn load_checked_from(path: &Path) -> LoadedSettings {
    // No file at all is a first run, not a fault.
    if !path.exists() {
        return LoadedSettings { settings: Settings::default(), problem: None };
    }
    match read_settings(path) {
        Ok(settings) => LoadedSettings { settings, problem: None },
        Err(problem) => LoadedSettings { settings: Settings::default(), problem: Some(problem) },
    }
}

pub fn load_settings_checked() -> LoadedSettings {
    load_checked_from(&config_path())
}

pub fn save_to(path: &Path, settings: &Settings) -> Result<(), String> {
    // A file Takeflow could not read is left exactly as it is. Writing over it
    // would replace settings that may only need one character fixed with a whole
    // set of defaults, and nothing would be left to recover them from.
    if load_checked_from(path).problem.is_some() {
        return Err(format!("{} could not be read, so it was left untouched. Fix or move it, then reopen Takeflow.", path.display()));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let json = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    fs::write(&temp, format!("{}\n", json)).map_err(|error| error.to_string())?;
    fs::rename(&temp, path).map_err(|error| error.to_string())
}

pub fn load_settings() -> Settings {
    load_settings_checked().settings
}

pub fn save_settings(patch: SettingsPatch) -> Result<Settings, String> {
    let next = apply_patch(load_settings(), patch);
    save_to(&config_path(), &next)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forward_slash_config_dir_is_tidied_to_one_separator() {
        let shown = normalize_separators(PathBuf::from("F:/takeflow-target/app-check")).join("config.json").to_string_lossy().to_string();
        if cfg!(windows) {
            assert_eq!(shown, "F:\\takeflow-target\\app-check\\config.json");
        } else {
            assert_eq!(shown, "F:/takeflow-target/app-check/config.json");
        }
    }
}
