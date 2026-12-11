pub mod apps;
pub mod diagnostics;
pub mod duplicates;
pub mod export;
pub mod ffprobe;
pub mod focus;
pub mod gap;
pub mod journal;
pub mod model;
pub mod naming;
pub mod plan;
pub mod probe_cache;
pub mod rename;
pub mod scan;
pub mod search;
pub mod sessions;
pub mod settings;
pub mod stats;
pub mod thumbs;
pub mod undo;
pub mod watch;

pub use apps::{app_key, assign_apps, detect_app, group_by_app, AppGroup, UNKNOWN_APP};
pub use diagnostics::{diagnostics_text, Diagnostics};
pub use duplicates::{duplicate_paths, find_duplicates, DuplicateGroup};
pub use export::{library_csv, library_markdown};
pub use ffprobe::{find_ffprobe, is_ffprobe_executable, probe_media, probe_status, resolve_ffprobe};
pub use focus::Focus;
pub use gap::suggest_gap;
pub use journal::{
    clear_journal_at, journal_path, load_journal_from, preview_recovery, recover_from, recover_interrupted_rename, save_journal_to, sidecar_of, JournalEntry,
    JournalSidecar, RenameJournal, JOURNAL_FILE,
};
pub use model::*;
pub use naming::{build_plan, render_template, sanitize_base_name, PreviewOptions, TemplateContext};
pub use plan::{free_all_variants, free_variant, preview_plan, rename_ready_entries, rename_with_plan, retarget_entry, PlanOptions};
pub use rename::apply_rename_plan;
pub use scan::{
    capture_time_ms, probe_recordings, read_library, read_library_streamed, recording_start_ms, refine_capture_times, relative_folder, scan_folder,
    sidecar_title, ScanOptions,
};
pub use search::Query;
pub use sessions::{group_into_sessions, sort_recordings, SESSION_GROUPING};
pub use settings::{
    apply_patch, apply_patch_in_scope, config_dir, config_path, effective_gap, effective_numbering, effective_template, folder_key, load_checked_from,
    load_from, load_settings, load_settings_checked, preset_for, preset_sets_more_than_names, remember_folder, save_gap, save_numbering, save_preset,
    save_settings, save_settings_in_scope, save_to, with_gap, with_numbering, with_preset, LoadedSettings, SettingsPatch, RECENT_LIMIT,
};
pub use stats::{summarize, LibraryStats};
pub use thumbs::{
    ensure_thumbnail, extract_ppm, find_ffmpeg, is_ffmpeg_executable, parse_ppm, read_thumbnail, resolve_ffmpeg, thumbnail_key, thumbnail_path_in,
    thumbnails_dir, Thumbnail, THUMBNAIL_DIR, THUMBNAIL_HEIGHT,
};
pub use undo::{
    clear_undo_at, history_path, load_history_from, load_undo_from, save_history_to, undo_from, undo_last_rename, RenameHistory, UndoRecord, HISTORY_FILE,
    HISTORY_LIMIT, LEGACY_FILE,
};
pub use watch::{list_takes, now_ms, settled_missing, settled_new_takes, stamps_of, TakeStamp, WatchReport, SETTLE_MS};
