use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ffprobe::{probe_media, probe_status};
use crate::model::{is_video_extension, ProbeStatus, Recording, ScanProgress, ScanResult};
use crate::probe_cache::ProbeCache;

/// How many `ffprobe` processes run at once. One per core is the most that can
/// help, and a cap keeps a 32-thread machine from starting thirty-two of them on
/// a folder whose files sit on one disk.
fn probe_concurrency() -> usize {
    std::thread::available_parallelism().map(|value| value.get()).unwrap_or(4).clamp(2, 8)
}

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

/// When a recording was captured, in milliseconds since the Unix epoch, from the
/// file stamps alone.
///
/// Copying or downloading a file keeps its content but gives it a fresh creation
/// time, so a folder that was moved here would otherwise be ordered by when it
/// landed rather than when it was recorded. The earlier of the two stamps is the
/// one that still belongs to the recording; a file written normally has a
/// creation time no later than its modification time, so it is unaffected.
///
/// This is the guess made before probing. Once `ffprobe` has read a duration,
/// `recording_start_ms` turns the modification stamp back into the actual start,
/// which is more precise than either stamp.
pub fn capture_time_ms(created_ms: i64, modified_ms: i64) -> i64 {
    match (created_ms, modified_ms) {
        (created, modified) if created > 0 && modified > 0 => created.min(modified),
        (created, _) if created > 0 => created,
        (_, modified) if modified > 0 => modified,
        _ => 0,
    }
}

/// When a recording started, in milliseconds since the Unix epoch.
///
/// A take is finished being written when its file is last modified, so the
/// modification stamp is the end of the recording — and, unlike the creation
/// stamp, it is the one a copy or a download keeps. Subtracting the duration
/// `ffprobe` read from the file walks back to when it began. `None` when there
/// is no usable duration or stamp, which leaves `capture_time_ms`'s answer.
pub fn recording_start_ms(modified_ms: i64, duration_sec: Option<f64>) -> Option<i64> {
    let duration = duration_sec?;
    if modified_ms <= 0 || !duration.is_finite() || duration <= 0.0 {
        return None;
    }
    let start = modified_ms - (duration * 1000.0).round() as i64;
    (start > 0).then_some(start)
}

/// Replaces the metadata guess with the start `ffprobe`'s duration works out,
/// then restores capture order. Takes without a duration keep their stamp.
///
/// The earliest evidence wins: a normally written file keeps its creation stamp,
/// while a copied one moves from its copy time back to the take's real start.
pub fn refine_capture_times(recordings: &mut [Recording]) {
    for recording in recordings.iter_mut() {
        let duration = recording.media.as_ref().and_then(|media| media.duration_sec);
        if let Some(start) = recording_start_ms(recording.modified_at_ms, duration) {
            recording.created_at_ms = recording.created_at_ms.min(start);
        }
    }
    crate::sessions::sort_in_place(recordings);
}

/// How much of a sidecar is read: a title is its first line, and a stray large
/// text file next to a take should cost nothing.
const SIDECAR_BYTES: u64 = 4_096;

/// The title written beside a take: the first non-empty line of `<take>.txt`.
///
/// A video file cannot be relied on to carry a title, so the usual place one is
/// written is a text file next to it. A missing, unreadable or empty sidecar is
/// simply no title — never an error, and never a reason to skip the take. A byte
/// order mark, which Windows editors happily add, is not part of the title.
pub fn sidecar_title(take: &Path) -> Option<String> {
    let file = std::fs::File::open(take.with_extension("txt")).ok()?;
    let mut text = String::new();
    file.take(SIDECAR_BYTES).read_to_string(&mut text).ok()?;
    text.lines().map(|line| line.trim_start_matches('\u{feff}').trim()).find(|line| !line.is_empty()).map(str::to_string)
}

/// The folder a take sits in, relative to the scanned folder, for the list.
///
/// `None` when the take is directly in the scanned folder or outside it, so a row
/// only names a folder when there is one to name; a flat library would otherwise
/// repeat the same line on every take.
pub fn relative_folder(path: &str, root: &str) -> Option<String> {
    let relative = Path::new(path).parent()?.strip_prefix(root).ok()?;
    if relative.as_os_str().is_empty() {
        return None;
    }
    Some(relative.to_string_lossy().to_string())
}

/// A video file as the walk finds it: everything a scan records before it asks
/// `ffprobe` anything, and nothing that needs the file open.
pub(crate) struct FoundVideo {
    pub path: std::path::PathBuf,
    pub file_name: String,
    pub ext: String,
    pub size_bytes: u64,
    pub created_ms: i64,
    pub modified_ms: i64,
}

/// Every video file at or below `folder`, and how many entries were skipped.
///
/// Folders that are symbolic links are not followed, so a link back into the tree
/// cannot loop, and a subfolder that cannot be read is left out rather than
/// failing the walk. Files are read, never written. `scan_folder` and the folder
/// watch both come through here, so what the watch notices is exactly what a
/// scan would list.
pub(crate) fn find_videos(folder: &Path) -> Result<(Vec<FoundVideo>, usize), String> {
    let mut pending = vec![std::fs::read_dir(folder).map_err(|error| format!("could not read {}: {error}", folder.display()))?];

    let mut found: Vec<FoundVideo> = Vec::new();
    let mut skipped_files: usize = 0;

    while let Some(entries) = pending.pop() {
        for entry in entries.flatten() {
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(_) => {
                    skipped_files += 1;
                    continue;
                }
            };

            if file_type.is_dir() {
                pending.extend(std::fs::read_dir(entry.path()).ok());
                continue;
            }

            if !file_type.is_file() {
                skipped_files += 1;
                continue;
            }

            let path = entry.path();
            let ext = path.extension().map(|value| format!(".{}", value.to_string_lossy().to_lowercase())).unwrap_or_default();
            if !is_video_extension(&ext) {
                skipped_files += 1;
                continue;
            }

            let Ok(metadata) = entry.metadata() else {
                skipped_files += 1;
                continue;
            };

            let modified_ms = timestamp_ms(metadata.modified().unwrap_or(UNIX_EPOCH));

            found.push(FoundVideo {
                file_name: entry.file_name().to_string_lossy().to_string(),
                ext,
                size_bytes: metadata.len(),
                created_ms: capture_time_ms(metadata.created().map(timestamp_ms).unwrap_or(0), modified_ms),
                modified_ms,
                path,
            });
        }
    }

    Ok((found, skipped_files))
}

/// Lists video files in a folder and in every folder below it. Files are read,
/// never written.
pub fn scan_folder(folder: &Path, options: &ScanOptions<'_>) -> Result<ScanOutput, String> {
    let (found, skipped_files) = find_videos(folder)?;

    let mut recordings: Vec<Recording> = found
        .into_iter()
        .map(|file| Recording {
            path: file.path.to_string_lossy().to_string(),
            file_name: file.file_name,
            ext: file.ext,
            size_bytes: file.size_bytes,
            created_at_ms: file.created_ms,
            modified_at_ms: file.modified_ms,
            media: None,
            probe_error: None,
            app: None,
            title: None,
        })
        .collect();

    // A title written beside a take is read here, on the scan thread, so the
    // session cards never touch the filesystem.
    for recording in &mut recordings {
        recording.title = sidecar_title(Path::new(&recording.path));
    }

    crate::sessions::sort_in_place(&mut recordings);

    let probe = probe_status(options.ffprobe_path);
    if options.probe {
        match probe.path.clone() {
            Some(ffprobe) => probe_with_cache(&mut recordings, Path::new(&ffprobe), &|_| {}),
            None => {
                let message = probe.error.clone().unwrap_or_else(|| "ffprobe unavailable".to_string());
                for recording in &mut recordings {
                    recording.probe_error = Some(message.clone());
                }
            }
        }
        refine_capture_times(&mut recordings);
    }

    // The file name is all there is before probing; a container title, when the
    // recorder wrote one, can still correct it later.
    crate::apps::assign_apps(&mut recordings);

    Ok(ScanOutput { recordings, skipped_files, probe })
}

/// Probes the takes this folder has not had read before, answering the rest from
/// the probe cache.
///
/// Only files whose size and modification stamp still match an entry are answered
/// from the cache, so a take that was written to, replaced or truncated is read
/// again; a rename changes neither, which is what keeps renaming a folder free.
/// The cache is an optimization, so a failure to write it never fails the scan and
/// a failed probe is not kept — the take is retried while the folder is open.
fn probe_with_cache(recordings: &mut [Recording], ffprobe: &Path, on_progress: &(dyn Fn(ScanProgress) + Sync)) {
    let mut cache = ProbeCache::load();
    let mut pending: Vec<usize> = Vec::new();
    let mut touched = false;

    for (index, recording) in recordings.iter_mut().enumerate() {
        if recording.media.is_some() {
            continue;
        }
        match cache.take(recording) {
            Some(media) => {
                // The row fills exactly as it would have when ffprobe answered.
                on_progress(ScanProgress { path: recording.path.clone(), media: Some(media.clone()), probe_error: None });
                cache.remember(recording, media.clone());
                recording.media = Some(media);
                touched = true;
            }
            None => pending.push(index),
        }
    }

    if !pending.is_empty() {
        let mut missing: Vec<Recording> = pending.iter().map(|index| recordings[*index].clone()).collect();
        probe_recordings(&mut missing, ffprobe, on_progress);
        for (index, probed) in pending.into_iter().zip(missing) {
            if let Some(media) = &probed.media {
                cache.remember(&probed, media.clone());
                touched = true;
            }
            recordings[index].media = probed.media;
            recordings[index].probe_error = probed.probe_error;
        }
    }

    if touched {
        let _ = cache.save();
    }
}

/// Probes missing metadata in parallel and reports each result as it arrives.
pub fn probe_recordings(recordings: &mut [Recording], ffprobe: &Path, on_progress: &(dyn Fn(ScanProgress) + Sync)) {
    let count = recordings.len();
    if count == 0 {
        return;
    }

    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Result<crate::model::MediaInfo, String>)>> = Mutex::new(Vec::with_capacity(count));
    let workers = probe_concurrency().min(count);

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
    read_library_streamed(folder, ffprobe_path, probe, &|_| {}, on_progress)
}

/// `read_library`, with the listing handed to `on_listing` before the first probe
/// starts.
///
/// The walk costs milliseconds next to `ffprobe`, so the window can draw every
/// row it is going to get — with the name, size and stamp the filesystem already
/// answers — instead of showing a blank list until the last take has been read.
/// The returned `ScanResult` is exactly what `read_library` would have returned;
/// only the timing of `on_listing` is new, and it fires only when there is a probe
/// to wait for.
pub fn read_library_streamed(
    folder: &Path,
    ffprobe_path: Option<&str>,
    probe: bool,
    on_listing: &(dyn Fn(ScanResult) + Sync),
    on_progress: &(dyn Fn(ScanProgress) + Sync),
) -> Result<ScanResult, String> {
    let mut output = scan_folder(folder, &ScanOptions { ffprobe_path, probe: false })?;

    if probe {
        on_listing(ScanResult {
            folder: folder.to_string_lossy().to_string(),
            recordings: output.recordings.clone(),
            skipped_files: output.skipped_files,
            probe: output.probe.clone(),
        });
        match output.probe.path.clone() {
            Some(ffprobe) => probe_with_cache(&mut output.recordings, Path::new(&ffprobe), on_progress),
            None => {
                let message = output.probe.error.clone().unwrap_or_else(|| "ffprobe unavailable".to_string());
                for recording in &mut output.recordings {
                    recording.probe_error = Some(message.clone());
                }
            }
        }
    }
    refine_capture_times(&mut output.recordings);

    crate::apps::assign_apps(&mut output.recordings);

    Ok(ScanResult { folder: folder.to_string_lossy().to_string(), recordings: output.recordings, skipped_files: output.skipped_files, probe: output.probe })
}
