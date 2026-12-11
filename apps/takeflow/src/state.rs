//! Library state, wired straight into `takeflow-core`.
//!
//! The Tauri app keeps this in a `Mutex<Library>` behind Tauri commands; here the
//! same core calls run on the UI thread except for the scan, which probes files
//! with ffprobe and therefore gets a worker thread and a channel. Everything the
//! UI reads (sessions, the rename preview) is recomputed from core when the inputs
//! change, never cached by hand.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use takeflow_core::{
    diagnostics_text, duplicate_paths, effective_gap, effective_numbering, effective_template, ensure_thumbnail, find_ffmpeg, free_all_variants, free_variant,
    group_by_app, group_into_sessions, history_path, journal_path, list_takes, load_history_from, load_journal_from, load_settings_checked, now_ms, preset_for,
    preset_sets_more_than_names, preview_plan, probe_status, read_library_streamed, read_thumbnail, recover_from, rename_ready_entries, retarget_entry,
    save_gap, save_history_to, save_numbering, save_preset, save_settings, settled_missing, settled_new_takes, stamps_of, thumbnail_key, thumbnail_path_in,
    thumbnails_dir, undo_last_rename, AppGroup, Diagnostics, Focus, NumberingScope, PlanConflict, PlanOptions, ProbeStatus, Query, Recording, RenameJournal,
    RenamePlan, RenameReport, ScanProgress, ScanResult, Session, Settings, SettingsPatch, UndoRecord, WatchReport,
};

enum ScanMessage {
    /// The folder as the walk found it, sent before the first probe returns so
    /// the rows can be drawn while their metadata is still being read.
    Listing(Box<ScanResult>),
    Progress(ScanProgress),
    Done(Box<Result<ScanResult, String>>),
}

/// How often the open folder is listed for takes that landed after the scan. It
/// is a read of the folder's entries only — no probing, no writes — so it stays
/// cheap on a large folder, and a few seconds of delay costs nothing.
const WATCH_INTERVAL: Duration = Duration::from_millis(2_000);

/// The background poll of the open folder. It only ever reports paths that are
/// new or changed since the scan; naming and renaming stay with the dialog.
struct Watch {
    rx: Receiver<WatchReport>,
    stop: Arc<AtomicBool>,
}

pub struct Toast {
    pub text: String,
    pub bad: bool,
    until: Instant,
}

/// Row frames, keyed by the cache key core gives a take's current version.
/// Interior-mutable so the list can ask for one while it borrows the library to
/// draw, and a texture is only uploaded once per take.
#[derive(Default)]
pub struct Thumbnails {
    textures: HashMap<String, egui::TextureHandle>,
    /// Frames an `ffmpeg` worker is already pulling, so a row drawn every frame
    /// does not start a new process every frame.
    loading: HashSet<String>,
    /// Takes `ffmpeg` could not read a frame from, so a broken file is not
    /// retried on every frame it is visible.
    failed: HashSet<String>,
    /// Extractions in flight. A folder of sixty takes must not start sixty
    /// `ffmpeg` processes; the rows that miss the cap try again on a later frame.
    active: usize,
}

/// How many frames are pulled at once. Enough to fill a screen of rows quickly,
/// few enough to leave the disk and the machine alone.
const MAX_CONCURRENT_THUMBS: usize = 3;

impl Toast {
    fn new(text: impl Into<String>, bad: bool) -> Self {
        Self { text: text.into(), bad, until: Instant::now() + Duration::from_millis(5200) }
    }
}

/// Which takes a rename covers: the checkbox selection, or everything in the folder.
/// How the library list is grouped: by recording session, by the game or app
/// each take came from, or not at all.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LibraryView {
    Sessions,
    Apps,
    /// One flat list in capture order, so nothing splits the folder up.
    None,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RenameScope {
    Selected,
    All,
}

/// A blocked take getting a name of its own: what core is asked to accept, what
/// has been typed so far, and why the last answer was refused.
pub struct RetargetDraft {
    pub path: String,
    pub from: String,
    pub base: String,
    pub error: Option<String>,
    /// Whether the field still has to take focus, which it does on the frame the
    /// row was clicked.
    pub focus: bool,
}

/// The confirm/result dialog, driven by the plan core just built for this scope.
pub struct RenameFlow {
    pub scope: RenameScope,
    pub plan: Option<RenamePlan>,
    pub error: Option<String>,
    pub running: bool,
    pub report: Option<RenameReport>,
    pub retarget: Option<RetargetDraft>,
    /// Where the arrow keys left the cursor in the review's nameable rows. It
    /// lives with the flow, so opening the dialog starts with nothing focused.
    pub focus: Focus,
    /// Takes given a name of their own, in the order they were named. They are no
    /// longer conflicts, but the review keeps listing them so the name can be
    /// changed again without closing the dialog and losing it.
    pub named: Vec<String>,
}

impl RenameFlow {
    pub fn conflicts(&self) -> usize {
        self.plan.as_ref().map(|plan| plan.conflicts).unwrap_or(0)
    }

    /// Entries that would actually change a name, which is what the button counts.
    pub fn actionable(&self) -> usize {
        self.plan.as_ref().map(|plan| plan.entries.iter().filter(|entry| entry.conflict == PlanConflict::None && entry.to != entry.from).count()).unwrap_or(0)
    }

    /// A plan that could not be built at all, which is the only thing the dialog
    /// cannot work around. Conflicts are the user's to review, not a dead end.
    pub fn broken(&self) -> bool {
        self.error.is_some()
    }
}

pub struct Library {
    pub settings: Settings,
    /// Why the settings file could not be read, when it exists but is unusable.
    /// The window shows it and offers to reload; the file is never written over.
    pub config_problem: Option<String>,
    pub probe: ProbeStatus,
    pub folder: Option<String>,
    pub recordings: Vec<Recording>,
    pub skipped: usize,
    pub sessions: Vec<Session>,
    /// The same takes, grouped by detected game or app.
    pub apps: Vec<AppGroup>,
    pub view: LibraryView,
    /// The search typed above the list. Only a filter: nothing is scanned or
    /// renamed differently because of it.
    pub search: String,
    pub plan: Option<RenamePlan>,
    pub plan_error: Option<String>,
    pub selected: HashSet<String>,
    pub gap: u32,
    /// The template in effect for the open folder, and the text being edited.
    pub template: String,
    /// Whether `template` has been typed into since the folder or settings load,
    /// which is what decides if an edit is worth writing back.
    template_dirty: bool,
    /// Whether the template box is editing the global template instead of the
    /// open folder's preset.
    pub editing_global: bool,
    pub numbering: NumberingScope,
    pub scanning: bool,
    pub probed: usize,
    pub toast: Option<Toast>,
    pub rename: Option<RenameFlow>,
    /// The banner under the toolbar, which stays after the dialog is dismissed.
    pub report: Option<RenameReport>,
    /// Whether `report` describes an undo rather than a rename.
    pub report_is_undo: bool,
    pub mcp_open: bool,
    pub mcp_snippet: Option<String>,
    /// The newest rename that can still be undone, as recorded on disk.
    pub undo: Option<UndoRecord>,
    /// How many finished renames are recorded, the newest included.
    pub undo_runs: usize,
    /// The "Undo the last rename?" card is open.
    pub undo_confirm: bool,
    /// A rename whose journal says it never finished, if one is on disk.
    pub recovery: Option<RenameJournal>,
    /// The "Restore the names an interrupted rename was moving?" card is open.
    pub recover_confirm: bool,

    /// Frames for the rows, and the `ffmpeg` that can pull them. Frames are a
    /// convenience: without ffmpeg the list draws its rows exactly as before.
    pub thumbnails: Arc<Mutex<Thumbnails>>,
    ffmpeg: Option<PathBuf>,
    /// Takes whose size and length match another take's, so a row can say so.
    pub duplicates: BTreeSet<String>,

    /// Takes the watch has seen land in the open folder since the scan. Shown as
    /// an offer; nothing about them has been renamed.
    pub new_takes: Vec<String>,
    /// Takes the scan listed that the folder no longer holds. The list keeps its
    /// rows until a rescan; the banner is what asks for one.
    pub missing_takes: Vec<String>,
    scan: Option<Receiver<ScanMessage>>,
    watch: Option<Watch>,
    /// Whether the scan now running was started by the new-takes offer, which
    /// then opens the review on what it found.
    review_after_scan: bool,
    rename_rx: Option<Receiver<Result<(RenamePlan, RenameReport), String>>>,
    sessions_dirty: bool,
    plan_due: Option<Instant>,
    save_due: Option<Instant>,
}

impl Library {
    pub fn new() -> Self {
        let loaded = load_settings_checked();
        let settings = loaded.settings;
        let probe = probe_status(settings.ffprobe_path.as_deref());
        let history = load_history_from(&history_path());
        // The open folder's own scope is what the window shows; a folder that
        // pins nothing reads the global values.
        let folder = settings.folder.clone();
        let gap = effective_gap(&settings, folder.as_deref());
        let numbering = effective_numbering(&settings, folder.as_deref());
        let template = effective_template(&settings, folder.as_deref()).to_string();
        Self {
            folder,
            gap,
            template,
            template_dirty: false,
            editing_global: false,
            numbering,
            probe,
            settings,
            config_problem: loaded.problem,
            recordings: Vec::new(),
            skipped: 0,
            sessions: Vec::new(),
            apps: Vec::new(),
            view: LibraryView::Sessions,
            search: String::new(),
            plan: None,
            plan_error: None,
            selected: HashSet::new(),
            scanning: false,
            probed: 0,
            toast: None,
            rename: None,
            report: None,
            report_is_undo: false,
            mcp_open: false,
            mcp_snippet: None,
            undo: history.newest().cloned(),
            undo_runs: history.len(),
            undo_confirm: false,
            recovery: load_journal_from(&journal_path()),
            recover_confirm: false,
            thumbnails: Arc::new(Mutex::new(Thumbnails::default())),
            ffmpeg: find_ffmpeg(None),
            duplicates: BTreeSet::new(),
            new_takes: Vec::new(),
            missing_takes: Vec::new(),
            scan: None,
            watch: None,
            review_after_scan: false,
            rename_rx: None,
            sessions_dirty: true,
            plan_due: None,
            save_due: None,
        }
    }

    /// The Tauri app scans the saved folder on boot; so does this.
    pub fn boot(&mut self) {
        if self.folder.is_some() {
            self.start_scan();
        }
    }

    pub fn start_scan(&mut self) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if self.scanning {
            return;
        }
        // Cheap, and it means installing ffmpeg and hitting Rescan starts the
        // frames without a restart.
        self.ffmpeg = find_ffmpeg(None);

        let ffprobe = self.settings.ffprobe_path.clone();
        let (sender, receiver) = channel();
        let progress_sender = Arc::new(Mutex::new(sender.clone()));

        self.scan = Some(receiver);
        self.scanning = true;
        self.probed = 0;
        // The plan belonged to the folder as the last read saw it, and its names
        // are about to be rebuilt from this read; until then the column is empty
        // rather than stale.
        self.plan = None;
        self.plan_error = None;

        std::thread::spawn(move || {
            let listing_sender = Arc::clone(&progress_sender);
            let on_listing = move |scan: ScanResult| {
                if let Ok(sender) = listing_sender.lock() {
                    let _ = sender.send(ScanMessage::Listing(Box::new(scan)));
                }
            };
            let on_progress = move |progress: ScanProgress| {
                if let Ok(sender) = progress_sender.lock() {
                    let _ = sender.send(ScanMessage::Progress(progress));
                }
            };
            let result = read_library_streamed(Path::new(&folder), ffprobe.as_deref(), true, &on_listing, &on_progress);
            let _ = sender.send(ScanMessage::Done(Box::new(result)));
        });
    }

    /// Lists the open folder every couple of seconds for takes that landed after
    /// the scan, so the window can offer a plan for them. Nothing here renames:
    /// the list is only what the dialog would then show.
    fn start_watch(&mut self) {
        self.stop_watch();
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let known = stamps_of(&self.recordings);
        let (sender, receiver) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let halted = Arc::clone(&stop);

        std::thread::spawn(move || {
            let mut witnessed = BTreeSet::new();
            loop {
                if halted.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(WATCH_INTERVAL);
                if halted.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(current) = list_takes(Path::new(&folder)) else {
                    continue;
                };
                let report =
                    WatchReport { new_takes: settled_new_takes(&known, &current, now_ms()), missing: settled_missing(&known, &current, &mut witnessed) };
                // A closed channel means the library is gone or the watch was restarted.
                if sender.send(report).is_err() {
                    return;
                }
            }
        });

        self.watch = Some(Watch { rx: receiver, stop });
    }

    /// Ends the current poll, and with it the offer that poll produced: the list
    /// belongs to the folder it was taken from, not to the next one.
    fn stop_watch(&mut self) {
        if let Some(watch) = self.watch.take() {
            watch.stop.store(true, Ordering::Relaxed);
        }
        self.new_takes.clear();
        self.missing_takes.clear();
    }

    /// Whether a poll is running, which is what keeps the window ticking while it
    /// would otherwise have nothing to redraw.
    pub fn watching(&self) -> bool {
        self.watch.is_some()
    }

    /// The offer's button: read the folder again and open the review on what it
    /// found. The dialog still needs a confirmation before any file moves.
    pub fn review_new_takes(&mut self) {
        if self.folder.is_none() || self.scanning || self.rename.is_some() {
            return;
        }
        self.review_after_scan = true;
        self.start_scan();
    }

    /// Drains worker messages and applies any debounced plan/settings work.
    /// Returns whether anything visible changed this frame.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut finished = false;

        // Drained first: taking the whole library as `&mut self` to apply a
        // message would otherwise collide with the receiver's borrow of it.
        let mut messages = Vec::new();
        if let Some(receiver) = self.scan.as_ref() {
            while let Ok(message) = receiver.try_recv() {
                messages.push(message);
            }
        }

        for message in messages {
            changed = true;
            match message {
                ScanMessage::Listing(scan) => {
                    // Rows now, names later: the plan needs the durations
                    // ffprobe is still reading, so `Done` builds it.
                    self.apply_listing(*scan);
                }
                ScanMessage::Progress(progress) => {
                    self.probed += 1;
                    if let Some(recording) = self.recordings.iter_mut().find(|recording| recording.path == progress.path) {
                        recording.media = progress.media;
                        recording.probe_error = progress.probe_error;
                    }
                }
                ScanMessage::Done(result) => {
                    finished = true;
                    match *result {
                        Ok(scan) => {
                            self.apply_listing(scan);
                            self.plan_due = Some(Instant::now());
                        }
                        Err(error) => {
                            self.recordings.clear();
                            self.sessions_dirty = true;
                            self.toast = Some(Toast::new(error, true));
                        }
                    }
                }
            }
        }

        // The watch thread cannot wake the window itself; the latest listing it
        // compared is read here.
        if let Some(watch) = self.watch.as_ref() {
            while let Ok(report) = watch.rx.try_recv() {
                if self.new_takes != report.new_takes {
                    self.new_takes = report.new_takes;
                    changed = true;
                }
                if self.missing_takes != report.missing {
                    self.missing_takes = report.missing;
                    changed = true;
                }
            }
        }

        if finished {
            self.scan = None;
            self.scanning = false;
            // The folder as this scan just read it is the baseline the watch
            // compares against, so nothing already listed is offered again.
            self.start_watch();
            if std::mem::take(&mut self.review_after_scan) && !self.recordings.is_empty() {
                self.open_rename(RenameScope::All);
            }
        }

        if self.sessions_dirty {
            self.sessions = group_into_sessions(&self.recordings, self.gap);
            self.apps = group_by_app(&self.recordings);
            self.duplicates = duplicate_paths(&self.recordings);
            self.sessions_dirty = false;
        }

        let now = Instant::now();
        if self.plan_due.is_some_and(|due| now >= due) {
            self.plan_due = None;
            self.recompute_plan();
            changed = true;
        }
        if self.save_due.is_some_and(|due| now >= due) {
            self.save_due = None;
            self.commit_template();
        }
        if self.toast.as_ref().is_some_and(|toast| now >= toast.until) {
            self.toast = None;
            changed = true;
        }

        if self.poll_rename() {
            changed = true;
        }

        changed
    }

    /// Applies the worker's rename outcome; the folder is rescanned so the list
    /// shows the names that are on disk now, not the ones the plan expected.
    fn poll_rename(&mut self) -> bool {
        let Some(receiver) = self.rename_rx.take() else {
            return false;
        };

        match receiver.try_recv() {
            Ok(Ok((_plan, report))) => {
                let (renamed, failed) = (report.renamed.len(), report.failed.len());
                if let Some(flow) = self.rename.as_mut() {
                    flow.running = false;
                    flow.report = Some(report.clone());
                }
                self.report = Some(report.clone());
                self.report_is_undo = false;
                self.selected.clear();
                self.toast = Some(Toast::new(
                    if failed > 0 { format!("Renamed {renamed} file(s), {failed} failed.") } else { format!("Renamed {renamed} file(s).") },
                    failed > 0,
                ));
                // Record what actually moved, so the window can offer the way back.
                if let Some(folder) = self.folder.clone() {
                    if let Err(error) = save_history_to(&history_path(), Path::new(&folder), &report) {
                        self.toast = Some(Toast::new(format!("Rename done, but undo was not recorded: {error}"), true));
                    }
                }
                let history = load_history_from(&history_path());
                self.undo = history.newest().cloned();
                self.undo_runs = history.len();
                self.recovery = load_journal_from(&journal_path());
                self.start_scan();
                true
            }
            Ok(Err(error)) => {
                if let Some(flow) = self.rename.as_mut() {
                    flow.running = false;
                    flow.error = Some(error);
                }
                true
            }
            Err(TryRecvError::Empty) => {
                self.rename_rx = Some(receiver);
                false
            }
            Err(TryRecvError::Disconnected) => true,
        }
    }

    /// True while a debounce timer or the scan is still running.
    pub fn busy(&self) -> bool {
        self.plan_due.is_some() || self.save_due.is_some() || self.scanning || self.rename_rx.is_some()
    }

    /// Takes the rows a read has so far: every take the walk found, with the
    /// name, size and stamp the filesystem gives. Called twice per scan — once
    /// with the listing, before any probe, and once with the finished result.
    fn apply_listing(&mut self, scan: ScanResult) {
        self.folder = Some(scan.folder);
        self.recordings = scan.recordings;
        self.skipped = scan.skipped_files;
        self.probe = scan.probe;
        let alive: HashSet<String> = self.recordings.iter().map(|recording| recording.path.clone()).collect();
        self.selected.retain(|path| alive.contains(path));
        self.sessions_dirty = true;
    }

    /// Reads the folder again, which is also what clears the removal banner: the
    /// paths it named belong to the folder as the last read saw it.
    pub fn rescan(&mut self) {
        self.missing_takes.clear();
        self.start_scan();
    }

    fn recompute_plan(&mut self) {
        let Some(folder) = self.folder.clone() else {
            self.plan = None;
            self.plan_error = None;
            return;
        };
        if self.recordings.is_empty() {
            self.plan = None;
            self.plan_error = None;
            return;
        }

        let template = self.template_for_plan();
        let options = PlanOptions { template: &template, numbering: self.numbering, gap_minutes: self.gap, only_paths: None };
        match preview_plan(Path::new(&folder), &self.recordings, &options) {
            Ok(plan) => {
                self.plan = Some(plan);
                self.plan_error = None;
            }
            Err(error) => {
                self.plan = None;
                self.plan_error = Some(error);
            }
        }
    }

    fn persist(&mut self, patch: SettingsPatch) {
        match save_settings(patch) {
            Ok(settings) => self.settings = settings,
            Err(error) => self.toast = Some(Toast::new(error, true)),
        }
    }

    /// Re-reads `config.json` after the file has been fixed. While it still
    /// cannot be read nothing changes, so the banner stays and the file is still
    /// left alone.
    pub fn reload_config(&mut self) {
        let loaded = load_settings_checked();
        if let Some(problem) = loaded.problem {
            self.config_problem = Some(problem);
            self.toast = Some(Toast::new("config.json still cannot be read.", true));
            return;
        }

        self.config_problem = None;
        self.settings = loaded.settings;
        self.probe = probe_status(self.settings.ffprobe_path.as_deref());
        self.folder = self.settings.folder.clone();
        // The file may have changed the folder's own scope, not just the globals.
        self.gap = effective_gap(&self.settings, self.folder.as_deref());
        self.numbering = effective_numbering(&self.settings, self.folder.as_deref());
        self.template = effective_template(&self.settings, self.folder.as_deref()).to_string();
        self.template_dirty = false;
        self.editing_global = false;
        self.selected.clear();
        self.rename = None;
        self.report = None;
        self.report_is_undo = false;
        self.stop_watch();
        if self.folder.is_none() {
            self.recordings.clear();
            self.sessions.clear();
            self.apps.clear();
            self.skipped = 0;
            self.plan = None;
            self.plan_error = None;
        } else {
            self.start_scan();
        }
        self.toast = Some(Toast::new("Settings reloaded.", false));
    }

    pub fn set_folder(&mut self, path: String) {
        // Setting the folder is opening it, so core records it in the recent
        // list as part of the same patch; the window only says which folder.
        self.persist(SettingsPatch { folder: Some(path.clone()), ..Default::default() });
        self.folder = Some(path.clone());
        // The open folder decides which scope is in effect: its own names, gap
        // and numbering, with the global ones behind whatever it does not set.
        self.gap = effective_gap(&self.settings, Some(path.as_str()));
        self.numbering = effective_numbering(&self.settings, Some(path.as_str()));
        self.template = effective_template(&self.settings, Some(path.as_str())).to_string();
        self.template_dirty = false;
        self.editing_global = false;
        self.selected.clear();
        self.report = None;
        self.report_is_undo = false;
        self.plan = None;
        self.plan_error = None;
        self.stop_watch();
        self.start_scan();
    }

    /// A row's frame, loaded from the cache or asked for in the background. It
    /// never blocks drawing: the first frames a scan shows arrive a moment later
    /// and the row is repainted when they do.
    pub fn thumbnail(&self, ctx: &egui::Context, recording: &Recording) -> Option<egui::TextureHandle> {
        let key = thumbnail_key(recording);
        let mut state = self.thumbnails.lock().ok()?;
        if let Some(cached) = state.textures.get(&key) {
            return Some(cached.clone());
        }
        if state.failed.contains(&key) || state.loading.contains(&key) || state.active >= MAX_CONCURRENT_THUMBS {
            return None;
        }

        let path = thumbnail_path_in(&thumbnails_dir(), recording);
        if path.is_file() {
            if let Some(frame) = read_thumbnail(&path) {
                let image = egui::ColorImage::from_rgba_unmultiplied([frame.width as usize, frame.height as usize], &frame.rgba);
                let texture = ctx.load_texture(key.clone(), image, egui::TextureOptions::LINEAR);
                state.textures.insert(key, texture.clone());
                return Some(texture);
            }
        }

        let ffmpeg = self.ffmpeg.clone()?;
        state.loading.insert(key.clone());
        state.active += 1;
        let recording = recording.clone();
        let thumbs = Arc::clone(&self.thumbnails);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let extracted = ensure_thumbnail(&ffmpeg, &recording, &thumbnails_dir()).is_ok();
            if let Ok(mut state) = thumbs.lock() {
                state.loading.remove(&key);
                state.active = state.active.saturating_sub(1);
                if !extracted {
                    state.failed.insert(key);
                }
            }
            ctx.request_repaint();
        });
        None
    }

    /// Gives every take the review still blocks the first free name core can
    /// find, so a folder where most names collide is one click rather than one
    /// click per take.
    pub fn fix_all_conflicts(&mut self) {
        let Some(flow) = self.rename.as_mut() else {
            return;
        };
        if flow.running {
            return;
        }
        let Some(plan) = flow.plan.as_mut() else {
            return;
        };
        let fixed = free_all_variants(plan);
        flow.focus.clear();
        self.toast = Some(if fixed > 0 {
            Toast::new(format!("Gave {fixed} take{} a free name.", if fixed == 1 { "" } else { "s" }), false)
        } else {
            Toast::new("Every variant of every blocked name is taken too.", true)
        });
    }

    /// A one-line message, the same toast the Tauri app shows after a copy.
    pub fn notice(&mut self, text: impl Into<String>, bad: bool) {
        self.toast = Some(Toast::new(text, bad));
    }

    /// Builds the MCP client config on first open, like `toggleMcp` in app.js.
    pub fn toggle_mcp(&mut self) {
        self.mcp_open = !self.mcp_open;
        if self.mcp_open && self.mcp_snippet.is_none() {
            self.mcp_snippet = Some(mcp_snippet());
        }
    }

    /// `open_data_folder`: the config directory, so the settings file is reachable.
    /// The bug-report block: this build, the ffprobe it resolved, and the
    /// settings that change what a scan does. Built in core so it is testable.
    pub fn diagnostics(&self) -> String {
        diagnostics_text(&Diagnostics {
            version: crate::VERSION,
            settings: &self.settings,
            folder: self.folder.as_deref(),
            probe: &self.probe,
            takes: self.recordings.len(),
            skipped: self.skipped,
        })
    }

    pub fn open_data_folder(&mut self) {
        let path = takeflow_core::config_dir();
        match std::fs::create_dir_all(&path).and_then(|()| shell_open(&path)) {
            Ok(()) => {}
            Err(error) => self.toast = Some(Toast::new(format!("Could not open {}: {error}", path.display()), true)),
        }
    }

    pub fn use_ffprobe(&mut self, path: String) {
        self.persist(SettingsPatch { ffprobe_path: Some(path.clone()), ..Default::default() });
        self.probe = probe_status(Some(path.as_str()));
        if self.probe.available {
            self.toast = Some(Toast::new("ffprobe connected.", false));
            if self.folder.is_some() {
                self.start_scan();
            }
        } else {
            self.toast = Some(Toast::new(self.probe.error.clone().unwrap_or_else(|| "ffprobe rejected that file.".to_string()), true));
        }
    }

    /// A gap choice belongs to the open folder when there is one, so two
    /// folders can group differently; with none open it is the global gap.
    pub fn set_gap(&mut self, gap: u32) {
        if gap == self.gap {
            return;
        }
        match save_gap(self.folder.as_deref(), gap) {
            Ok(settings) => {
                self.settings = settings;
                self.gap = effective_gap(&self.settings, self.folder.as_deref());
            }
            Err(error) => self.toast = Some(Toast::new(error, true)),
        }
        self.sessions = group_into_sessions(&self.recordings, self.gap);
        self.recompute_plan();
    }

    pub fn set_view(&mut self, view: LibraryView) {
        self.view = view;
    }

    /// Turns the window's transitions down to nothing. The window reads the
    /// saved value once a frame, so the change lands on the next frame.
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        if reduce == self.settings.reduce_motion {
            return;
        }
        self.settings.reduce_motion = reduce;
        self.persist(SettingsPatch { reduce_motion: Some(reduce), ..Default::default() });
    }

    /// Numbering follows the gap: the open folder keeps its own, the app with
    /// no folder open writes the global choice.
    pub fn set_numbering(&mut self, numbering: NumberingScope) {
        if numbering == self.numbering {
            return;
        }
        match save_numbering(self.folder.as_deref(), numbering) {
            Ok(settings) => {
                self.settings = settings;
                self.numbering = effective_numbering(&self.settings, self.folder.as_deref());
            }
            Err(error) => self.toast = Some(Toast::new(error, true)),
        }
        self.recompute_plan();
    }

    /// Called on every keystroke: refresh the preview shortly, save later.
    pub fn template_edited(&mut self) {
        self.template_dirty = true;
        self.plan_due = Some(Instant::now() + Duration::from_millis(180));
        self.save_due = Some(Instant::now() + Duration::from_millis(700));
    }

    pub fn token_inserted(&mut self, token: &str) {
        self.template.push_str(token);
        self.template_dirty = true;
        self.plan_due = Some(Instant::now() + Duration::from_millis(180));
        self.save_due = Some(Instant::now() + Duration::from_millis(400));
    }

    /// True when the open folder has names of its own rather than the global
    /// template. A folder that only pins its gap has a preset and still counts
    /// as following the global template.
    pub fn template_is_preset(&self) -> bool {
        self.folder.as_deref().and_then(|folder| preset_for(&self.settings, folder)).is_some_and(|preset| preset.name_template.is_some())
    }

    /// True when the open folder has saved anything of its own, so there is a
    /// scope for "Use global" to clear even if it holds no names.
    pub fn folder_has_preset(&self) -> bool {
        self.folder.as_deref().and_then(|folder| preset_for(&self.settings, folder)).is_some()
    }

    /// True when "Use global" would clear more than the folder's names, because
    /// its preset also pins a gap or numbering.
    pub fn use_global_clears_scope(&self) -> bool {
        self.folder.as_deref().is_some_and(|folder| preset_sets_more_than_names(&self.settings, folder))
    }

    /// The template a rename would use right now. While the global template is
    /// being edited, a folder that has its own preset still renames with it, so
    /// the preview keeps matching what the rename will do.
    fn template_for_plan(&self) -> String {
        if self.editing_global && self.template_is_preset() {
            effective_template(&self.settings, self.folder.as_deref()).to_string()
        } else {
            self.template.clone()
        }
    }

    /// Typing into the template makes it the open folder's own template; with no
    /// folder open there is nothing to attach it to, so it stays global. While
    /// the global template is open for editing, the edit goes there instead.
    fn commit_template(&mut self) {
        if !self.template_dirty || !self.template.contains("{n}") {
            return;
        }
        let template = self.template.clone();
        match self.folder.clone().filter(|_| !self.editing_global) {
            Some(folder) => match save_preset(&folder, Some(&template)) {
                Ok(settings) => self.settings = settings,
                Err(error) => self.toast = Some(Toast::new(error, true)),
            },
            None => self.persist(SettingsPatch { name_template: Some(template), ..Default::default() }),
        }
        self.template_dirty = false;
    }

    /// Switches the template box to the global template without dropping the
    /// open folder's preset, so a folder can stay on its own names.
    pub fn edit_global_template(&mut self) {
        self.commit_template();
        self.editing_global = true;
        self.template = self.settings.name_template.clone();
        self.template_dirty = false;
        self.recompute_plan();
        self.toast = Some(Toast::new("Editing the global template.", false));
    }

    /// Switches back to the template the open folder renames with.
    pub fn edit_folder_template(&mut self) {
        self.commit_template();
        self.editing_global = false;
        self.template = effective_template(&self.settings, self.folder.as_deref()).to_string();
        self.template_dirty = false;
        self.recompute_plan();
    }

    /// Drops the open folder's preset, so it uses the global template again.
    pub fn use_global_template(&mut self) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        match save_preset(&folder, None) {
            Ok(settings) => {
                self.settings = settings;
                self.editing_global = false;
                self.template = self.settings.name_template.clone();
                self.template_dirty = false;
                // Dropping the preset drops the whole scope, so the folder's gap
                // and numbering return to the global ones with it.
                self.gap = effective_gap(&self.settings, self.folder.as_deref());
                self.numbering = effective_numbering(&self.settings, self.folder.as_deref());
                self.sessions = group_into_sessions(&self.recordings, self.gap);
                self.recompute_plan();
                self.toast = Some(Toast::new("This folder uses the global settings again.", false));
            }
            Err(error) => self.toast = Some(Toast::new(error, true)),
        }
    }

    /// Opens the dialog on a fresh plan for this scope, so what it shows is what
    /// the rename will do even if the template changed a moment ago.
    pub fn open_rename(&mut self, scope: RenameScope) {
        if self.rename.is_some() {
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let only_paths = match scope {
            RenameScope::Selected => {
                if self.selected.is_empty() {
                    return;
                }
                // A search narrows what a rename covers, not what is remembered:
                // the dialog never moves a take the list is not showing.
                let paths: Vec<String> = if self.search.trim().is_empty() {
                    self.selected.iter().cloned().collect()
                } else {
                    let visible = self.visible_paths();
                    self.selected.iter().filter(|path| visible.contains(*path)).cloned().collect()
                };
                if paths.is_empty() {
                    return;
                }
                Some(paths)
            }
            RenameScope::All => None,
        };

        // Flush anything typed a moment ago, then name from whatever is now in
        // effect for this folder (its preset, or the global template).
        self.commit_template();
        let template = effective_template(&self.settings, Some(folder.as_str())).to_string();
        let options = PlanOptions { template: &template, numbering: self.numbering, gap_minutes: self.gap, only_paths };
        let (plan, error) = match preview_plan(Path::new(&folder), &self.recordings, &options) {
            Ok(plan) => (Some(plan), None),
            Err(error) => (None, Some(error)),
        };

        self.rename = Some(RenameFlow { scope, plan, error, running: false, report: None, retarget: None, focus: Focus::default(), named: Vec::new() });
    }

    /// Opens the name field on a blocked take. It starts on the first free name
    /// at or after the one the template wanted — the name itself when it is free,
    /// then ` (2)`, ` (3)` — with the reason it was blocked above it, so the
    /// common collision is one click rather than typing.
    pub fn begin_retarget(&mut self, path: &str) {
        let Some(flow) = self.rename.as_mut() else {
            return;
        };
        if flow.running || flow.retarget.as_ref().is_some_and(|draft| draft.path == path) {
            return;
        }
        let Some(plan) = flow.plan.as_ref() else {
            return;
        };
        let Some(entry) = plan.entries.iter().find(|entry| entry.path == path) else {
            return;
        };
        // Core suggests the name; the field stays editable, and `retarget_entry`
        // re-checks whatever lands in it before the plan takes it.
        let wanted = entry.to.strip_suffix(entry.ext.as_str()).unwrap_or(&entry.to).to_string();
        let base = free_variant(plan, path).unwrap_or(wanted);
        flow.retarget = Some(RetargetDraft { path: path.to_string(), from: entry.from.clone(), base, error: None, focus: true });
    }

    /// Hands the typed name to core, which checks it against the folder and the
    /// rest of the plan; a refused name leaves the take blocked and says why.
    pub fn apply_retarget(&mut self) {
        let Some(flow) = self.rename.as_mut() else {
            return;
        };
        if flow.running {
            return;
        }
        let Some((path, base)) = flow.retarget.as_ref().map(|draft| (draft.path.clone(), draft.base.clone())) else {
            return;
        };
        let Some(plan) = flow.plan.as_mut() else {
            return;
        };
        let outcome = retarget_entry(plan, &path, &base);
        match outcome {
            Ok(()) => {
                flow.retarget = None;
                // The keyboard journey through this row is over; the next Enter
                // should confirm the rename, not reopen the field.
                flow.focus.clear();
                if !flow.named.contains(&path) {
                    flow.named.push(path);
                }
            }
            Err(error) => {
                if let Some(draft) = flow.retarget.as_mut() {
                    draft.error = Some(error);
                }
            }
        }
    }

    pub fn cancel_retarget(&mut self) {
        if let Some(flow) = self.rename.as_mut() {
            if !flow.running {
                flow.retarget = None;
                // Naming is over, so Enter goes back to meaning the dialog's own
                // button rather than reopening the field it just closed.
                flow.focus.clear();
            }
        }
    }

    /// Where the arrow keys have left the cursor among the review's nameable
    /// rows, clamped to the rows the dialog is drawing now.
    pub fn rename_focus(&self, len: usize) -> Option<usize> {
        self.rename.as_ref().and_then(|flow| flow.focus.resolve(len))
    }

    pub fn step_rename_focus(&mut self, len: usize, delta: isize) {
        if let Some(flow) = self.rename.as_mut() {
            flow.focus.step(len, delta);
        }
    }

    /// The name being typed for a blocked take, for the dialog's field.
    pub fn rename_draft(&mut self) -> Option<&mut RetargetDraft> {
        self.rename.as_mut().and_then(|flow| flow.retarget.as_mut())
    }

    pub fn confirm_rename(&mut self) {
        let Some(flow) = self.rename.as_ref() else {
            return;
        };
        if flow.running || flow.report.is_some() || flow.broken() || flow.actionable() == 0 {
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        // The plan is applied exactly as reviewed, never rebuilt: the takes whose
        // names are free move, the rest keep the names they have, and a name typed
        // for a blocked take is the name that lands. Rebuilding a conflict-free
        // plan here would silently drop those typed names.
        let Some(plan) = flow.plan.clone() else {
            return;
        };

        self.commit_template();

        if let Some(flow) = self.rename.as_mut() {
            flow.running = true;
        }

        let (sender, receiver) = channel();
        self.rename_rx = Some(receiver);
        std::thread::spawn(move || {
            let _ = sender.send(rename_ready_entries(Path::new(&folder), &plan, true).map(|report| (plan, report)));
        });
    }

    /// Closing is ignored mid-rename: the worker is already touching files.
    pub fn dismiss_rename(&mut self) {
        if self.rename.as_ref().is_some_and(|flow| !flow.running) {
            self.rename = None;
        }
    }

    /// Only offer undo for the folder the record was written in.
    pub fn can_undo(&self) -> bool {
        self.undo.as_ref().is_some_and(|record| self.folder.as_deref() == Some(record.folder.as_str()))
    }

    /// The record is the same one core wrote, so the card counts its pairs.
    pub fn request_undo(&mut self) {
        if self.can_undo() && self.rename.is_none() {
            self.undo_confirm = true;
        }
    }

    pub fn dismiss_undo(&mut self) {
        self.undo_confirm = false;
    }

    /// Restores the recorded names through core, then rescans like a rename does.
    pub fn confirm_undo(&mut self) {
        self.undo_confirm = false;
        match undo_last_rename(true) {
            Ok(report) => {
                let (restored, failed) = (report.renamed.len(), report.failed.len());
                self.report = Some(report);
                self.report_is_undo = true;
                let history = load_history_from(&history_path());
                self.undo = history.newest().cloned();
                self.undo_runs = history.len();
                self.selected.clear();
                self.toast = Some(Toast::new(
                    if failed > 0 { format!("Restored {restored} name(s), {failed} failed.") } else { format!("Restored {restored} original name(s).") },
                    failed > 0,
                ));
                self.start_scan();
            }
            Err(error) => {
                let history = load_history_from(&history_path());
                self.undo = history.newest().cloned();
                self.undo_runs = history.len();
                self.toast = Some(Toast::new(error, true));
            }
        }
    }

    /// A journal is only written while a rename is running and only cleared when
    /// it finishes, so one on disk means a rename never got to the end.
    pub fn can_recover(&self) -> bool {
        self.recovery.is_some()
    }

    pub fn request_recover(&mut self) {
        if self.can_recover() && self.rename.is_none() {
            self.recover_confirm = true;
        }
    }

    pub fn dismiss_recover(&mut self) {
        self.recover_confirm = false;
    }

    /// Puts back the names an interrupted rename was moving, through core, then
    /// rescans like a rename does.
    pub fn confirm_recover(&mut self) {
        self.recover_confirm = false;
        match recover_from(&journal_path(), true) {
            Ok(report) => {
                let (restored, failed) = (report.renamed.len(), report.failed.len());
                self.report = Some(report);
                self.report_is_undo = true;
                self.recovery = load_journal_from(&journal_path());
                self.selected.clear();
                self.toast = Some(Toast::new(
                    if failed > 0 {
                        format!("Restored {restored} name(s), {failed} failed.")
                    } else {
                        format!("Restored {restored} name(s) after an interrupted rename.")
                    },
                    failed > 0,
                ));
                if self.folder.is_some() {
                    self.start_scan();
                }
            }
            Err(error) => {
                self.recovery = load_journal_from(&journal_path());
                self.toast = Some(Toast::new(error, true));
            }
        }
    }

    /// The takes the list is drawing: everything when the field is empty, and
    /// otherwise what the search kept, card by card. One rule from core, so the
    /// rows, the counts and the selection all agree about what "shown" means.
    pub fn visible_paths(&self) -> HashSet<String> {
        let query = Query::new(&self.search);
        let mut paths = HashSet::new();
        if query.is_empty() {
            paths.extend(self.recordings.iter().map(|recording| recording.path.clone()));
            return paths;
        }
        match self.view {
            LibraryView::Sessions => {
                for session in &self.sessions {
                    paths.extend(query.shown_in_session(session).into_iter().map(|recording| recording.path.clone()));
                }
            }
            LibraryView::Apps => {
                for group in &self.apps {
                    paths.extend(query.shown_in_group(group).into_iter().map(|recording| recording.path.clone()));
                }
            }
            // Nothing is grouped, so the search matches each take on its own.
            LibraryView::None => {
                paths.extend(self.recordings.iter().filter(|recording| query.matches_recording(recording)).map(|recording| recording.path.clone()));
            }
        }
        paths
    }

    /// Select-all, and its undo, cover what the list shows. A filter must not
    /// reach for takes it is not drawing, and a second click must not silently
    /// leave the selection it cannot see.
    pub fn select_all_shown(&mut self) {
        let visible = self.visible_paths();
        if !visible.is_empty() && visible.iter().all(|path| self.selected.contains(path)) {
            for path in &visible {
                self.selected.remove(path);
            }
        } else {
            self.selected.extend(visible);
        }
    }
}

/// The snippet `mcp_snippet` builds in the Tauri app: the MCP server executable
/// that ships beside this one, pointed at the same config directory.
fn mcp_snippet() -> String {
    let directory = std::env::current_exe().ok().and_then(|path| path.parent().map(Path::to_path_buf)).unwrap_or_default();
    let command = directory.join(if cfg!(windows) { "takeflow-mcp.exe" } else { "takeflow-mcp" });
    let data = takeflow_core::config_dir();
    format!(
        "{{\n  \"mcpServers\": {{\n    \"takeflow\": {{\n      \"command\": {},\n      \"args\": [],\n      \"env\": {{\n        \"TAKEFLOW_CONFIG_DIR\": {}\n      }}\n    }}\n  }}\n}}",
        json_string(&command.to_string_lossy()),
        json_string(&data.to_string_lossy()),
    )
}

/// Only what a Windows or POSIX path can contain needs escaping here.
fn json_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 2);
    escaped.push('"');
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            other if (other as u32) < 0x20 => escaped.push_str(&format!("\\u{:04x}", other as u32)),
            other => escaped.push(other),
        }
    }
    escaped.push('"');
    escaped
}

#[cfg(windows)]
fn shell_open(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("explorer").arg(path).spawn().map(|_| ())
}

#[cfg(target_os = "macos")]
fn shell_open(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("open").arg(path).spawn().map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn shell_open(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("xdg-open").arg(path).spawn().map(|_| ())
}

/// Show a take in the platform's file manager with the file itself selected.
/// This is the same shell hand-off as `shell_open`, with the extra switch each
/// platform needs to highlight one entry in its folder.
pub fn reveal_in_explorer(path: &str) -> std::io::Result<()> {
    reveal_path(Path::new(path))
}

#[cfg(windows)]
fn reveal_path(path: &Path) -> std::io::Result<()> {
    // explorer's `/select,` switch takes the object right after the comma; the
    // whole argument is quoted by `Command` when the path has spaces.
    std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn().map(|_| ())
}

#[cfg(target_os = "macos")]
fn reveal_path(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("open").arg("-R").arg(path).spawn().map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn reveal_path(path: &Path) -> std::io::Result<()> {
    // xdg-open cannot select a file, so it opens the folder that holds it.
    std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn().map(|_| ())
}
