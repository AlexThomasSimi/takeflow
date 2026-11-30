use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::ffprobe::is_ffprobe_executable;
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

/// How many folders the quick-switch list keeps: enough for a few projects,
/// short enough to read at a glance.
pub const RECENT_LIMIT: usize = 6;

/// The recent folders as they should be stored: trimmed, newest first, one
/// entry per folder (a trailing separator or, on Windows, a different case does
/// not make a second entry), and never more than `RECENT_LIMIT` of them.
pub fn sanitize_recent(folders: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut recent: Vec<String> = Vec::new();
    for folder in folders {
        let trimmed = folder.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = folder_key(trimmed);
        if recent.iter().any(|kept| folder_key(kept) == key) {
            continue;
        }
        recent.push(trimmed.to_string());
        if recent.len() == RECENT_LIMIT {
            break;
        }
    }
    recent
}

/// The recent list with `folder` moved to the front. Pure, so the window and the
/// settings file go through the same rule and both have a test.
pub fn remember_folder(folders: &[String], folder: &str) -> Vec<String> {
    let mut next = Vec::with_capacity(folders.len() + 1);
    next.push(folder.to_string());
    next.extend(folders.iter().cloned());
    sanitize_recent(next)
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
    pub recent_folders: Option<Vec<String>>,
}

pub fn normalize(mut settings: Settings) -> Settings {
    if settings.folder.as_ref().map(|folder| folder.trim().is_empty()).unwrap_or(false) {
        settings.folder = None;
    }
    // The recent list is sanitized on the way in, so a hand-edited file cannot
    // keep a duplicate, a blank entry or an unbounded list. A settings file
    // written before the list existed opens its folder into it.
    let recent = std::mem::take(&mut settings.recent_folders);
    settings.recent_folders = sanitize_recent(recent);
    if settings.recent_folders.is_empty() {
        if let Some(folder) = settings.folder.clone() {
            settings.recent_folders = vec![folder];
        }
    }
    if !is_gap_minutes(settings.gap_minutes) {
        settings.gap_minutes = 15;
    }
    if !settings.name_template.contains("{n}") {
        settings.name_template = DEFAULT_TEMPLATE.to_string();
    }
    // A path that is not ffprobe would be run as a program on every scan, so a
    // hand-edited config cannot hand the app a different executable.
    if settings.ffprobe_path.as_deref().is_some_and(|path| path.trim().is_empty() || !is_ffprobe_executable(Path::new(path))) {
        settings.ffprobe_path = None;
    }
    // A field a preset cannot use is dropped rather than the whole preset: a
    // folder with an unrenderable template still gets to keep the gap it chose,
    // and every dropped field falls back to the global setting on its own.
    for preset in settings.presets.values_mut() {
        if preset.name_template.as_ref().is_some_and(|template| !template.contains("{n}")) {
            preset.name_template = None;
        }
        if preset.gap_minutes.is_some_and(|gap| !is_gap_minutes(gap)) {
            preset.gap_minutes = None;
        }
    }
    // A preset that pins nothing is the global scope wearing a folder's name.
    settings
        .presets
        .retain(|key, preset| !key.trim().is_empty() && (preset.name_template.is_some() || preset.gap_minutes.is_some() || preset.numbering.is_some()));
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

/// True when dropping the folder's preset would reset more than its names: the
/// preset pins a gap or numbering of its own. The window warns about this next
/// to "Use global", which clears the whole scope.
pub fn preset_sets_more_than_names(settings: &Settings, folder: &str) -> bool {
    preset_for(settings, folder).is_some_and(|preset| preset.gap_minutes.is_some() || preset.numbering.is_some())
}

fn preset_field<'a, T>(settings: &'a Settings, folder: Option<&str>, pick: impl Fn(&'a NamePreset) -> Option<T>) -> Option<T> {
    folder.and_then(|folder| preset_for(settings, folder)).and_then(pick)
}

/// The template a rename in `folder` has to use: the folder's own preset when it
/// has one, otherwise the global template.
pub fn effective_template<'a>(settings: &'a Settings, folder: Option<&str>) -> &'a str {
    preset_field(settings, folder, |preset| preset.name_template.as_deref()).unwrap_or(settings.name_template.as_str())
}

/// The gap a scan of `folder` groups sessions by: the folder's own when it set
/// one, otherwise the global gap.
pub fn effective_gap(settings: &Settings, folder: Option<&str>) -> u32 {
    preset_field(settings, folder, |preset| preset.gap_minutes).unwrap_or(settings.gap_minutes)
}

/// Whether a rename in `folder` counts across it or restarts per session.
pub fn effective_numbering(settings: &Settings, folder: Option<&str>) -> NumberingScope {
    preset_field(settings, folder, |preset| preset.numbering).unwrap_or(settings.numbering)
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
            // A preset that already pins a gap or numbering keeps it: naming a
            // folder must not quietly reset the rest of its scope.
            settings.presets.entry(key).or_default().name_template = Some(template.to_string());
        }
        Some(_) => {}
        None => {
            // Clearing a preset clears the whole scope, which is what makes
            // "use the global settings again" mean one thing.
            settings.presets.remove(&key);
        }
    }
    settings
}

/// The settings a gap choice means. With a folder open the choice is saved to
/// that folder's preset — creating one if it has none — so the next folder, and
/// the app with none open, keep their own; with no folder open it is the global
/// gap. A gap no chip offers is refused rather than stored.
pub fn with_gap(settings: Settings, folder: Option<&str>, gap: u32) -> Settings {
    if !is_gap_minutes(gap) {
        return settings;
    }
    with_scope(settings, folder, |preset| preset.gap_minutes = Some(gap), |global| global.gap_minutes = gap)
}

/// Same rule as `with_gap`, for where the counter runs.
pub fn with_numbering(settings: Settings, folder: Option<&str>, numbering: NumberingScope) -> Settings {
    with_scope(settings, folder, |preset| preset.numbering = Some(numbering), |global| global.numbering = numbering)
}

fn with_scope(
    mut settings: Settings,
    folder: Option<&str>,
    save_to_preset: impl FnOnce(&mut NamePreset),
    save_to_global: impl FnOnce(&mut Settings),
) -> Settings {
    match folder {
        Some(folder) => {
            let key = folder_key(folder);
            if key.is_empty() {
                return settings;
            }
            save_to_preset(settings.presets.entry(key).or_default());
        }
        None => save_to_global(&mut settings),
    }
    normalize(settings)
}

/// Persists a gap choice for one folder (or the whole app) and returns the
/// settings as saved.
pub fn save_gap(folder: Option<&str>, gap: u32) -> Result<Settings, String> {
    let next = with_gap(load_settings(), folder, gap);
    save_to(&config_path(), &next)?;
    Ok(next)
}

/// Persists a numbering choice for one folder (or the whole app).
pub fn save_numbering(folder: Option<&str>, numbering: NumberingScope) -> Result<Settings, String> {
    let next = with_numbering(load_settings(), folder, numbering);
    save_to(&config_path(), &next)?;
    Ok(next)
}

/// Persists a preset change for one folder and returns the settings as saved.
pub fn save_preset(folder: &str, template: Option<&str>) -> Result<Settings, String> {
    let next = with_preset(load_settings(), folder, template);
    save_to(&config_path(), &next)?;
    Ok(next)
}

pub fn apply_patch(mut settings: Settings, patch: SettingsPatch) -> Settings {
    if let Some(folder) = patch.folder {
        let folder = if folder.trim().is_empty() { None } else { Some(folder) };
        // Setting the folder is opening it, so the recent list follows from the
        // patch too, not only from the window's picker.
        if let Some(named) = folder.as_deref() {
            settings.recent_folders = remember_folder(&settings.recent_folders, named);
        }
        settings.folder = folder;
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
        settings.ffprobe_path = if ffprobe.trim().is_empty() || !is_ffprobe_executable(Path::new(ffprobe.trim())) { None } else { Some(ffprobe) };
    }
    if let Some(reduce) = patch.reduce_motion {
        settings.reduce_motion = reduce;
    }
    if let Some(recent) = patch.recent_folders {
        settings.recent_folders = sanitize_recent(recent);
    }
    normalize(settings)
}

/// `apply_patch`, except a gap and numbering in the patch go to `scope`'s
/// preset when a folder is named — the same rule the window's chips follow —
/// while the rest of the patch, the template included, stays global. A `None`
/// scope keeps the old behaviour of writing both globally.
pub fn apply_patch_in_scope(mut settings: Settings, mut patch: SettingsPatch, scope: Option<&str>) -> Settings {
    let gap = patch.gap_minutes.take();
    let numbering = patch.numbering.take();
    settings = apply_patch(settings, patch);
    if let Some(gap) = gap {
        settings = with_gap(settings, scope, gap);
    }
    if let Some(numbering) = numbering {
        settings = with_numbering(settings, scope, numbering);
    }
    normalize(settings)
}

/// Persists a patch with the folder scoping of `apply_patch_in_scope`.
pub fn save_settings_in_scope(patch: SettingsPatch, scope: Option<&str>) -> Result<Settings, String> {
    let next = apply_patch_in_scope(load_settings(), patch, scope);
    save_to(&config_path(), &next)?;
    Ok(next)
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

    #[test]
    fn opening_a_folder_moves_it_to_the_front_without_duplicating_it() {
        let mut recent = Vec::new();
        for name in ["a", "b", "c"] {
            recent = remember_folder(&recent, &format!("C:/clips/{name}"));
        }
        assert_eq!(recent, vec!["C:/clips/c".to_string(), "C:/clips/b".to_string(), "C:/clips/a".to_string()]);

        let again = remember_folder(&recent, "C:/clips/a");
        assert_eq!(again, vec!["C:/clips/a".to_string(), "C:/clips/c".to_string(), "C:/clips/b".to_string()]);
        assert_eq!(again.len(), 3, "an old folder moves, it is not added twice");
    }

    #[test]
    fn the_recent_list_is_capped_and_ignores_blank_paths() {
        let mut recent = Vec::new();
        for index in 0..(RECENT_LIMIT + 4) {
            recent = remember_folder(&recent, &format!("C:/clips/{index}"));
        }
        assert_eq!(recent.len(), RECENT_LIMIT);
        assert_eq!(recent[0], format!("C:/clips/{}", RECENT_LIMIT + 3), "newest first");
        assert!(remember_folder(&[], "   ").is_empty(), "a blank path is not a folder");
    }

    #[test]
    fn a_trailing_separator_does_not_make_a_second_recent_entry() {
        let once = remember_folder(&[], "F:/Clips/Takes/");
        let twice = remember_folder(&once, "F:/Clips/Takes");
        assert_eq!(twice.len(), 1);
        assert_eq!(twice[0], "F:/Clips/Takes");
    }

    #[cfg(windows)]
    #[test]
    fn windows_treats_two_cases_as_the_same_folder() {
        let once = remember_folder(&[], "F:/Clips/Takes");
        let twice = remember_folder(&once, "f:/clips/takes");
        assert_eq!(twice.len(), 1);
    }
}
