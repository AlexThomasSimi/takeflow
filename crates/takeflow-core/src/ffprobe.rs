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

/// The part of the lookup that depends only on its arguments, so the order can be
/// tested without mutating the process environment.
pub fn resolve_ffprobe(custom: Option<&str>, app_dir: Option<&Path>, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let name = ffprobe_file_name();
    if let Some(custom) = custom {
        let candidate = PathBuf::from(custom);
        if candidate.is_file() {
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

fn parse_output(raw: &str) -> Result<MediaInfo, String> {
    let parsed: Value = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    let stream = parsed.get("streams").and_then(|streams| streams.get(0)).cloned().unwrap_or(Value::Null);

    let rate = |key: &str| stream.get(key).and_then(|value| value.as_str());
    let duration = parsed
        .get("format")
        .and_then(|format| format.get("duration"))
        .and_then(|value| value.as_str())
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite());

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
        duration_sec: duration.map(|value| (value * 1000.0).round() / 1000.0),
    })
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
        .arg("stream=avg_frame_rate,r_frame_rate,width,height,codec_name")
        .arg("-show_entries")
        .arg("format=duration:format_tags=title")
        .arg("-of")
        .arg("json")
        .arg(file.as_os_str())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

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
            parse_output(&raw)
        }
    }
}
