//! Library state, wired straight into `takeflow-core`.
//!
//! The Tauri app keeps this in a `Mutex<Library>` behind Tauri commands; here the
//! same core calls run on the UI thread except for the scan, which probes files
//! with ffprobe and therefore gets a worker thread and a channel. Everything the
//! UI reads (sessions, the rename preview) is recomputed from core when the inputs
//! change, never cached by hand.

use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use takeflow_core::{
    group_into_sessions, load_settings, preview_plan, probe_status, read_library, save_settings, NumberingScope, PlanOptions, ProbeStatus, Recording,
    RenamePlan, ScanProgress, ScanResult, Session, Settings, SettingsPatch,
};

enum ScanMessage {
    Progress(ScanProgress),
    Done(Box<Result<ScanResult, String>>),
}

pub struct Toast {
    pub text: String,
    pub bad: bool,
    until: Instant,
}

impl Toast {
    fn new(text: impl Into<String>, bad: bool) -> Self {
        Self { text: text.into(), bad, until: Instant::now() + Duration::from_millis(5200) }
    }
}

pub struct Library {
    pub settings: Settings,
    pub probe: ProbeStatus,
    pub folder: Option<String>,
    pub recordings: Vec<Recording>,
    pub skipped: usize,
    pub sessions: Vec<Session>,
    pub plan: Option<RenamePlan>,
    pub plan_error: Option<String>,
    pub selected: HashSet<String>,
    pub gap: u32,
    pub template: String,
    pub numbering: NumberingScope,
    pub scanning: bool,
    pub probed: usize,
    pub toast: Option<Toast>,

    scan: Option<Receiver<ScanMessage>>,
    sessions_dirty: bool,
    plan_due: Option<Instant>,
    save_due: Option<Instant>,
}

impl Library {
    pub fn new() -> Self {
        let settings = load_settings();
        let probe = probe_status(settings.ffprobe_path.as_deref());
        Self {
            folder: settings.folder.clone(),
            gap: settings.gap_minutes,
            template: settings.name_template.clone(),
            numbering: settings.numbering,
            probe,
            settings,
            recordings: Vec::new(),
            skipped: 0,
            sessions: Vec::new(),
            plan: None,
            plan_error: None,
            selected: HashSet::new(),
            scanning: false,
            probed: 0,
            toast: None,
            scan: None,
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

        let ffprobe = self.settings.ffprobe_path.clone();
        let (sender, receiver) = channel();
        let progress_sender = Arc::new(Mutex::new(sender.clone()));

        self.scan = Some(receiver);
        self.scanning = true;
        self.probed = 0;

        std::thread::spawn(move || {
            let on_progress = move |progress: ScanProgress| {
                if let Ok(sender) = progress_sender.lock() {
                    let _ = sender.send(ScanMessage::Progress(progress));
                }
            };
            let result = read_library(Path::new(&folder), ffprobe.as_deref(), true, &on_progress);
            let _ = sender.send(ScanMessage::Done(Box::new(result)));
        });
    }

    /// Drains worker messages and applies any debounced plan/settings work.
    /// Returns whether anything visible changed this frame.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut finished = false;

        if let Some(receiver) = self.scan.as_ref() {
            while let Ok(message) = receiver.try_recv() {
                changed = true;
                match message {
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
                                self.folder = Some(scan.folder);
                                self.recordings = scan.recordings;
                                self.skipped = scan.skipped_files;
                                self.probe = scan.probe;
                                let alive: HashSet<String> = self.recordings.iter().map(|recording| recording.path.clone()).collect();
                                self.selected.retain(|path| alive.contains(path));
                                self.sessions_dirty = true;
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
        }

        if finished {
            self.scan = None;
            self.scanning = false;
        }

        if self.sessions_dirty {
            self.sessions = group_into_sessions(&self.recordings, self.gap);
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

        changed
    }

    /// True while a debounce timer or the scan is still running.
    pub fn busy(&self) -> bool {
        self.plan_due.is_some() || self.save_due.is_some() || self.scanning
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

        let options = PlanOptions { template: &self.template, numbering: self.numbering, gap_minutes: self.gap, only_paths: None };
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

    pub fn set_folder(&mut self, path: String) {
        self.persist(SettingsPatch { folder: Some(path.clone()), ..Default::default() });
        self.folder = Some(path);
        self.selected.clear();
        self.plan = None;
        self.plan_error = None;
        self.start_scan();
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

    pub fn set_gap(&mut self, gap: u32) {
        if gap == self.gap {
            return;
        }
        self.gap = gap;
        self.persist(SettingsPatch { gap_minutes: Some(gap), ..Default::default() });
        self.sessions = group_into_sessions(&self.recordings, gap);
        self.recompute_plan();
    }

    pub fn set_numbering(&mut self, numbering: NumberingScope) {
        if numbering == self.numbering {
            return;
        }
        self.numbering = numbering;
        self.persist(SettingsPatch { numbering: Some(numbering), ..Default::default() });
        self.recompute_plan();
    }

    /// Called on every keystroke: refresh the preview shortly, save later.
    pub fn template_edited(&mut self) {
        self.plan_due = Some(Instant::now() + Duration::from_millis(180));
        self.save_due = Some(Instant::now() + Duration::from_millis(700));
    }

    pub fn token_inserted(&mut self, token: &str) {
        self.template.push_str(token);
        self.plan_due = Some(Instant::now() + Duration::from_millis(180));
        self.save_due = Some(Instant::now() + Duration::from_millis(400));
    }

    fn commit_template(&mut self) {
        if self.template.contains("{n}") {
            let template = self.template.clone();
            self.persist(SettingsPatch { name_template: Some(template), ..Default::default() });
        }
    }

    pub fn select_all(&mut self) {
        if self.selected.len() == self.recordings.len() {
            self.selected.clear();
        } else {
            self.selected = self.recordings.iter().map(|recording| recording.path.clone()).collect();
        }
    }
}
