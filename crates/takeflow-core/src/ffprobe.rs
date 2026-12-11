use std::env;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::Value;
use wait_timeout::ChildExt;

use crate::model::{MediaInfo, ProbeStatus};

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

fn ffprobe_file_name() -> &'static str {
    if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    }
}

/// Looks for a working ffprobe in this order: the explicit setting, a copy beside
/// the running executable, then PATH, then common installs.
///
/// The beside-the-exe step is what makes a portable build work: people unzip
/// Takeflow into an empty folder, drop ffprobe next to `takeflow.exe`, and expect
/// the metadata columns to fill in without touching PATH.
pub fn find_ffprobe(custom: Option<&str>) -> Option<PathBuf> {
    let app_dir = env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let path_var = env::var_os("PATH");
    resolve_ffprobe(custom, app_dir.as_deref(), path_var.as_deref()).or_else(platform_fallbacks)
}

/// Whether a path names an ffprobe executable.
///
/// Takeflow runs whatever program it is pointed at, so a settings file — or an
/// agent driving the MCP server — could otherwise turn the next scan into a run
/// of any binary on the machine. The name is the one thing that can be checked
/// without executing the file; a copy of ffprobe renamed to something else has to
/// keep its name to be used.
pub fn is_ffprobe_executable(path: &Path) -> bool {
    path.file_name().map(|name| name.to_string_lossy().to_ascii_lowercase()).is_some_and(|name| name == "ffprobe" || name == "ffprobe.exe")
}

/// The part of the lookup that depends only on its arguments, so the order can be
/// tested without mutating the process environment.
pub fn resolve_ffprobe(custom: Option<&str>, app_dir: Option<&Path>, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let name = ffprobe_file_name();
    if let Some(custom) = custom {
        let candidate = PathBuf::from(custom);
        if is_ffprobe_executable(&candidate) && candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(dir) = app_dir {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(path_var) = path_var {
        for dir in env::split_paths(path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Install layouts that are not on PATH on Windows.
fn platform_fallbacks() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }

    let local_app_data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let program_files = env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Program Files"));

    let mut direct: Vec<PathBuf> = Vec::new();
    if let Some(local) = &local_app_data {
        direct.push(local.join("Microsoft").join("WinGet").join("Links").join("ffprobe.exe"));
    }
    direct.push(PathBuf::from("C:\\ffmpeg\\bin\\ffprobe.exe"));
    direct.push(program_files.join("ffmpeg").join("bin").join("ffprobe.exe"));
    for candidate in direct {
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    // WinGet package folders, e.g. Gyan.FFmpeg_.../ffmpeg-9.0.1-full_build/bin/ffprobe.exe
    if let Some(local) = &local_app_data {
        let packages = local.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(entries) = std::fs::read_dir(&packages) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if !entry.path().is_dir() || !name.contains("ffmpeg") {
                    continue;
                }
                let Ok(versions) = std::fs::read_dir(entry.path()) else {
                    continue;
                };
                for version in versions.flatten() {
                    let candidate = version.path().join("bin").join("ffprobe.exe");
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }

    None
}

pub fn probe_status(custom: Option<&str>) -> ProbeStatus {
    match find_ffprobe(custom) {
        Some(path) => ProbeStatus { available: true, path: Some(path.to_string_lossy().to_string()), error: None },
        None => ProbeStatus {
            available: false,
            path: None,
            error: Some("ffprobe was not found. Put ffprobe beside takeflow.exe, install FFmpeg, or use Locate ffprobe.".to_string()),
        },
    }
}

fn parse_rate(rate: Option<&str>) -> Option<f64> {
    let rate = rate?;
    let mut parts = rate.split('/');
    let numerator: f64 = parts.next()?.parse().ok()?;
    let denominator: f64 = match parts.next() {
        Some(value) => value.parse().ok()?,
        None => 1.0,
    };
    if !numerator.is_finite() || !denominator.is_finite() || denominator == 0.0 {
        return None;
    }
    let value = numerator / denominator;
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    Some((value * 1000.0).round() / 1000.0)
}

/// Seconds rounded to milliseconds, rejecting the `N/A` and non-finite values
/// ffprobe writes when a container carries no duration.
fn parse_seconds(value: Option<&str>) -> Option<f64> {
    value?.parse::<f64>().ok().filter(|value| value.is_finite() && *value >= 0.0).map(|value| (value * 1000.0).round() / 1000.0)
}

fn parse_output(raw: &str) -> Result<MediaInfo, String> {
    let parsed: Value = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    let stream = parsed.get("streams").and_then(|streams| streams.get(0)).cloned().unwrap_or(Value::Null);

    let rate = |key: &str| stream.get(key).and_then(|value| value.as_str());
    let format_duration = parsed.get("format").and_then(|format| format.get("duration")).and_then(|value| value.as_str());
    let stream_duration = stream.get("duration").and_then(|value| value.as_str());
    // The container's duration comes first; the stream's own is the fallback for
    // files whose header never got the container duration written.
    let duration = parse_seconds(format_duration).or_else(|| parse_seconds(stream_duration));

    let title = parsed
        .get("format")
        .and_then(|format| format.get("tags"))
        .and_then(|tags| tags.get("title"))
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string());

    Ok(MediaInfo {
        title,
        fps: parse_rate(rate("avg_frame_rate")).or_else(|| parse_rate(rate("r_frame_rate"))),
        width: stream.get("width").and_then(|value| value.as_u64()).map(|value| value as u32),
        height: stream.get("height").and_then(|value| value.as_u64()).map(|value| value as u32),
        codec: stream.get("codec_name").and_then(|value| value.as_str()).map(|value| value.to_string()),
        duration_sec: duration,
    })
}

/// The end of the last video packet, for containers with no duration at all.
///
/// A Matroska file cut off mid-write is the case this exists for: ffprobe reports
/// no `format.duration`, so the LENGTH cell showed `—` for a take that is minutes
/// long. Demuxing the packets costs a second or two, and only runs for takes whose
/// metadata has no duration.
fn probe_packet_duration(ffprobe: &Path, file: &Path) -> Option<f64> {
    let mut command = Command::new(ffprobe);
    command
        .arg("-v")
        .arg("error")
        .arg("-select_streams")
        .arg("v:0")
        .arg("-show_entries")
        .arg("packet=pts_time,duration_time")
        .arg("-of")
        .arg("csv=p=0")
        .arg(file.as_os_str())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_window(&mut command);

    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    // Read while the child runs: a packet list is larger than the pipe buffer, so
    // waiting first would deadlock until the timeout.
    let reader = std::thread::spawn(move || {
        let mut raw = String::new();
        let _ = stdout.read_to_string(&mut raw);
        raw
    });

    let finished = child.wait_timeout(PROBE_TIMEOUT).ok()?;
    if finished.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let raw = reader.join().ok()?;
    finished?;
    duration_from_packets(&raw)
}

/// The largest packet end in `ffprobe -of csv` output (`pts_time,duration_time`).
/// Lines ffprobe could not measure (`N/A`) are skipped.
fn duration_from_packets(raw: &str) -> Option<f64> {
    let mut longest: Option<f64> = None;
    for line in raw.lines() {
        let mut fields = line.trim().split(',');
        let Some(start) = parse_seconds(fields.next()) else {
            continue;
        };
        let length = parse_seconds(fields.next()).unwrap_or(0.0);
        let end = start + length;
        longest = Some(longest.map_or(end, |best| best.max(end)));
    }
    longest.map(|value| (value * 1000.0).round() / 1000.0).filter(|value| *value > 0.0)
}

/// Windows would otherwise flash a console window for every probe, and for every
/// frame the thumbnail cache pulls.
pub(crate) fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Reads FPS, resolution, codec and duration. Never writes to the file.
pub fn probe_media(ffprobe: &Path, file: &Path) -> Result<MediaInfo, String> {
    let mut command = Command::new(ffprobe);
    command
        .arg("-v")
        .arg("error")
        .arg("-select_streams")
        .arg("v:0")
        .arg("-show_entries")
        .arg("stream=avg_frame_rate,r_frame_rate,width,height,codec_name,duration")
        .arg("-show_entries")
        .arg("format=duration:format_tags=title")
        .arg("-of")
        .arg("json")
        .arg(file.as_os_str())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    hide_window(&mut command);

    let mut child = command.spawn().map_err(|error| format!("could not start ffprobe: {error}"))?;

    match child.wait_timeout(PROBE_TIMEOUT).map_err(|error| error.to_string())? {
        None => {
            let _ = child.kill();
            let _ = child.wait();
            Err("ffprobe timed out".to_string())
        }
        Some(status) => {
            let mut raw = String::new();
            if let Some(mut stdout) = child.stdout.take() {
                stdout.read_to_string(&mut raw).map_err(|error| error.to_string())?;
            }
            if !status.success() {
                return Err(format!("ffprobe exited with {status}"));
            }
            let mut media = parse_output(&raw)?;
            if media.duration_sec.is_none() {
                media.duration_sec = probe_packet_duration(ffprobe, file);
            }
            Ok(media)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{duration_from_packets, parse_output};

    #[test]
    fn a_missing_container_duration_falls_back_to_the_streams() {
        let raw = r#"{"streams":[{"codec_name":"h264","width":1920,"height":1080,"avg_frame_rate":"60/1","duration":"66.500000"}],"format":{}}"#;
        assert_eq!(parse_output(raw).unwrap().duration_sec, Some(66.5));
    }

    #[test]
    fn the_last_packet_measures_a_container_with_no_duration() {
        let raw = "0.000000,0.016000\n66.483000,0.016000\n66.500000,0.016000\n66.517000,0.016000\n";
        assert_eq!(duration_from_packets(raw), Some(66.533));
        assert_eq!(duration_from_packets("N/A,N/A\n"), None);
        assert_eq!(duration_from_packets(""), None);
    }
}
