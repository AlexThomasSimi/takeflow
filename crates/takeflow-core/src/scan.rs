use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ffprobe::{probe_media, probe_status};
use crate::model::{is_video_extension, ProbeStatus, Recording, ScanProgress, ScanResult};

const PROBE_CONCURRENCY: usize = 4;

pub struct ScanOptions<'a> {
    pub ffprobe_path: Option<&'a str>,
    pub probe: bool,
}

pub struct ScanOutput {
    pub recordings: Vec<Recording>,
    pub skipped_files: usize,
    pub probe: ProbeStatus,
}

fn timestamp_ms(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

/// When a recording was captured, in milliseconds since the Unix epoch.
///
/// Copying or downloading a file keeps its content but gives it a fresh creation
/// time, so a folder that was moved here would otherwise be ordered by when it
/// landed rather than when it was recorded. The earlier of the two stamps is the
/// one that still belongs to the recording; a file written normally has a
/// creation time no later than its modification time, so it is unaffected.
pub fn capture_time_ms(created_ms: i64, modified_ms: i64) -> i64 {
    match (created_ms, modified_ms) {
        (created, modified) if created > 0 && modified > 0 => created.min(modified),
        (created, _) if created > 0 => created,
        (_, modified) if modified > 0 => modified,
        _ => 0,
    }
}

/// Lists video files in a folder (top level only). Files are read, never written.
pub fn scan_folder(folder: &Path, options: &ScanOptions<'_>) -> Result<ScanOutput, String> {
    let entries = std::fs::read_dir(folder).map_err(|error| format!("could not read {}: {error}", folder.display()))?;

    let mut recordings: Vec<Recording> = Vec::new();
    let mut skipped_files: usize = 0;

    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(file_type) if file_type.is_file() => {}
            _ => {
                skipped_files += 1;
                continue;
            }
        }

        let ext = path.extension().map(|value| format!(".{}", value.to_string_lossy().to_lowercase())).unwrap_or_default();
        if !is_video_extension(&ext) {
            skipped_files += 1;
            continue;
        }

        let Ok(metadata) = entry.metadata() else {
            skipped_files += 1;
            continue;
        };

        let modified = timestamp_ms(metadata.modified().unwrap_or(UNIX_EPOCH));
        let created = capture_time_ms(metadata.created().map(timestamp_ms).unwrap_or(0), modified);

        recordings.push(Recording {
            path: path.to_string_lossy().to_string(),
            file_name: entry.file_name().to_string_lossy().to_string(),
            ext,
            size_bytes: metadata.len(),
            created_at_ms: created,
            modified_at_ms: modified,
            media: None,
            probe_error: None,
            app: None,
        });
    }

    recordings.sort_by(|a, b| {
        a.created_at_ms
            .cmp(&b.created_at_ms)
            .then_with(|| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()))
            .then_with(|| a.file_name.cmp(&b.file_name))
    });

    let probe = probe_status(options.ffprobe_path);
    if options.probe {
        match probe.path.clone() {
            Some(ffprobe) => probe_recordings(&mut recordings, Path::new(&ffprobe), &|_| {}),
            None => {
                let message = probe.error.clone().unwrap_or_else(|| "ffprobe unavailable".to_string());
                for recording in &mut recordings {
                    recording.probe_error = Some(message.clone());
                }
            }
        }
    }

    // The file name is all there is before probing; a container title, when the
    // recorder wrote one, can still correct it later.
    crate::apps::assign_apps(&mut recordings);

    Ok(ScanOutput { recordings, skipped_files, probe })
}

/// Probes missing metadata in parallel and reports each result as it arrives.
pub fn probe_recordings(recordings: &mut [Recording], ffprobe: &Path, on_progress: &(dyn Fn(ScanProgress) + Sync)) {
    let count = recordings.len();
    if count == 0 {
        return;
    }

    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Result<crate::model::MediaInfo, String>)>> = Mutex::new(Vec::with_capacity(count));
    let workers = PROBE_CONCURRENCY.min(count);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= count {
                    break;
                }
                let recording = &recordings[index];
                let outcome = probe_media(ffprobe, Path::new(&recording.path));
                let progress = match &outcome {
                    Ok(media) => ScanProgress { path: recording.path.clone(), media: Some(media.clone()), probe_error: None },
                    Err(error) => ScanProgress { path: recording.path.clone(), media: None, probe_error: Some(error.clone()) },
                };
                on_progress(progress);
                if let Ok(mut results) = results.lock() {
                    results.push((index, outcome));
                }
            });
        }
    });

    if let Ok(results) = results.into_inner() {
        for (index, outcome) in results {
            match outcome {
                Ok(media) => recordings[index].media = Some(media),
                Err(error) => recordings[index].probe_error = Some(error),
            }
        }
    }
}

/// Scans a folder and optionally fills media metadata, streaming probe progress.
pub fn read_library(folder: &Path, ffprobe_path: Option<&str>, probe: bool, on_progress: &(dyn Fn(ScanProgress) + Sync)) -> Result<ScanResult, String> {
    let mut output = scan_folder(folder, &ScanOptions { ffprobe_path, probe: false })?;

    if probe {
        match output.probe.path.clone() {
            Some(ffprobe) => probe_recordings(&mut output.recordings, Path::new(&ffprobe), on_progress),
            None => {
                let message = output.probe.error.clone().unwrap_or_else(|| "ffprobe unavailable".to_string());
                for recording in &mut output.recordings {
                    recording.probe_error = Some(message.clone());
                }
            }
        }
    }

    crate::apps::assign_apps(&mut output.recordings);

    Ok(ScanResult { folder: folder.to_string_lossy().to_string(), recordings: output.recordings, skipped_files: output.skipped_files, probe: output.probe })
}
