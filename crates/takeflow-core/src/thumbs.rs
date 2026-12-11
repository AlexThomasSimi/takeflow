//! Thumbnail frames for the library.
//!
//! `ffprobe` can say how long a take is; only a frame says what it looks like.
//! Frames are pulled by `ffmpeg` and cached as binary PPM, which carries its own
//! width and height in an ASCII header. That keeps both sides simple: the window
//! never has to be told the source resolution, and neither side needs an image
//! decoder — a PPM is a header and then RGB bytes.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use wait_timeout::ChildExt;

use crate::model::Recording;

/// How tall a cached frame is; the width follows the take's aspect ratio.
pub const THUMBNAIL_HEIGHT: u32 = 96;
/// The folder under the config directory where frames are cached.
pub const THUMBNAIL_DIR: &str = "thumbnails";
/// A frame is a convenience, so a wedged `ffmpeg` must not hold the cache forever.
const EXTRACT_TIMEOUT: Duration = Duration::from_secs(15);
/// Pull the frame a little way into the take: the first frame is often a fade or
/// a loading screen.
const SEEK_FRACTION: f64 = 0.1;
const MAX_SEEK_SEC: f64 = 5.0;

pub fn thumbnails_dir() -> PathBuf {
    crate::settings::config_dir().join(THUMBNAIL_DIR)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The cache name for one version of a take: its path plus the size and stamp
/// that change when the file is rewritten.
///
/// A rename changes neither, exactly like the probe cache, so a renamed take
/// keeps the frame it already had instead of paying for another `ffmpeg` run.
pub fn thumbnail_key(recording: &Recording) -> String {
    let identity = format!("{}\u{1}{}\u{1}{}", recording.path, recording.size_bytes, recording.modified_at_ms);
    format!("{:016x}", fnv1a(identity.as_bytes()))
}

pub fn thumbnail_path_in(dir: &Path, recording: &Recording) -> PathBuf {
    dir.join(format!("{}.ppm", thumbnail_key(recording)))
}

fn ffmpeg_name() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

/// Whether a path names an ffmpeg executable. Like `ffprobe`, the program the
/// settings point at is run, so its name is checked before it ever is.
pub fn is_ffmpeg_executable(path: &Path) -> bool {
    path.file_name().map(|name| name.to_string_lossy().to_ascii_lowercase()).is_some_and(|name| name == "ffmpeg" || name == "ffmpeg.exe")
}

/// The part of the lookup that depends only on its arguments, so the order can be
/// tested without touching the process environment.
pub fn resolve_ffmpeg(custom: Option<&str>, app_dir: Option<&Path>, path_var: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(custom) = custom {
        let candidate = PathBuf::from(custom);
        if is_ffmpeg_executable(&candidate) && candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(dir) = app_dir {
        let candidate = dir.join(ffmpeg_name());
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(path_var) = path_var {
        for dir in std::env::split_paths(path_var) {
            let candidate = dir.join(ffmpeg_name());
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Looks for ffmpeg the same way ffprobe is found, ending at the ffprobe the app
/// already located — an FFmpeg install puts both tools in the same `bin` folder.
/// `None` means no frames, and the library draws without them.
pub fn find_ffmpeg(custom: Option<&str>) -> Option<PathBuf> {
    let app_dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let path_var = std::env::var_os("PATH");
    resolve_ffmpeg(custom, app_dir.as_deref(), path_var.as_deref()).or_else(|| {
        crate::ffprobe::find_ffprobe(None).and_then(|probe| {
            let candidate = probe.parent()?.join(ffmpeg_name());
            candidate.is_file().then_some(candidate)
        })
    })
}

/// One decoded frame, as the window can hand straight to a texture.
#[derive(Clone, Debug, PartialEq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Reads one unsigned header number, skipping whitespace and `#` comments.
fn ppm_number(raw: &[u8], cursor: &mut usize) -> Option<u32> {
    loop {
        while *cursor < raw.len() && raw[*cursor].is_ascii_whitespace() {
            *cursor += 1;
        }
        if *cursor < raw.len() && raw[*cursor] == b'#' {
            while *cursor < raw.len() && raw[*cursor] != b'\n' {
                *cursor += 1;
            }
            continue;
        }
        break;
    }
    let start = *cursor;
    while *cursor < raw.len() && raw[*cursor].is_ascii_digit() {
        *cursor += 1;
    }
    if start == *cursor {
        return None;
    }
    std::str::from_utf8(&raw[start..*cursor]).ok()?.parse().ok()
}

/// Reads the binary PPM `ffmpeg` writes (`P6`, width, height, maxval, pixels).
///
/// Returns RGBA because that is what a texture wants; PPM stores RGB. Anything
/// that is not a 255-level P6 is refused rather than guessed at, so a truncated
/// frame shows as no thumbnail instead of a scrambled one.
pub fn parse_ppm(raw: &[u8]) -> Option<Thumbnail> {
    if raw.len() < 10 || &raw[..2] != b"P6" {
        return None;
    }
    let mut cursor = 2usize;
    let width = ppm_number(raw, &mut cursor)?;
    let height = ppm_number(raw, &mut cursor)?;
    let maxval = ppm_number(raw, &mut cursor)?;
    if width == 0 || height == 0 || maxval != 255 {
        return None;
    }
    // Exactly one whitespace byte separates the header from the pixels.
    if !raw.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        return None;
    }
    cursor += 1;

    let pixels = usize::try_from(u64::from(width) * u64::from(height) * 3).ok()?;
    let data = raw.get(cursor..cursor.checked_add(pixels)?)?;
    let mut rgba = Vec::with_capacity(data.len() / 3 * 4);
    let (pixels, _) = data.as_chunks::<3>();
    for pixel in pixels {
        rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
    }
    Some(Thumbnail { width, height, rgba })
}

/// Asks `ffmpeg` for one frame of `video`, as PPM bytes.
pub fn extract_ppm(ffmpeg: &Path, video: &Path, duration_sec: Option<f64>) -> Result<Vec<u8>, String> {
    let mut command = Command::new(ffmpeg);
    command.arg("-v").arg("error").arg("-nostdin");
    if let Some(duration) = duration_sec.filter(|value| value.is_finite() && *value > 0.0) {
        let seek = (duration * SEEK_FRACTION).min(MAX_SEEK_SEC);
        command.arg("-ss").arg(format!("{seek:.3}"));
    }
    command
        .arg("-i")
        .arg(video.as_os_str())
        .arg("-frames:v")
        .arg("1")
        .arg("-an")
        .arg("-sn")
        .arg("-vf")
        .arg(format!("scale=-2:{THUMBNAIL_HEIGHT}"))
        .arg("-f")
        .arg("image2pipe")
        .arg("-vcodec")
        .arg("ppm")
        .arg("-")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    crate::ffprobe::hide_window(&mut command);

    let mut child = command.spawn().map_err(|error| format!("could not start ffmpeg: {error}"))?;
    let mut stdout = child.stdout.take().ok_or_else(|| "ffmpeg produced no output".to_string())?;
    // Read while it runs: a frame is larger than the pipe buffer.
    let reader = std::thread::spawn(move || {
        let mut raw = Vec::new();
        let _ = stdout.read_to_end(&mut raw);
        raw
    });

    let finished = child.wait_timeout(EXTRACT_TIMEOUT).map_err(|error| error.to_string())?;
    let Some(status) = finished else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("ffmpeg timed out".to_string());
    };
    if !status.success() {
        return Err("ffmpeg could not read a frame".to_string());
    }
    let raw = reader.join().map_err(|_| "ffmpeg output was lost".to_string())?;
    parse_ppm(&raw).ok_or_else(|| "ffmpeg did not return a usable frame".to_string())?;
    Ok(raw)
}

/// The frame for a take, extracting and caching it the first time.
pub fn ensure_thumbnail(ffmpeg: &Path, recording: &Recording, dir: &Path) -> Result<PathBuf, String> {
    let path = thumbnail_path_in(dir, recording);
    if path.is_file() {
        return Ok(path);
    }

    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let duration = recording.media.as_ref().and_then(|media| media.duration_sec);
    let raw = extract_ppm(ffmpeg, Path::new(&recording.path), duration)?;

    // Written beside its final name and moved into place, so a half-written
    // frame is never read as a whole one.
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temp, &raw).map_err(|error| error.to_string())?;
    std::fs::rename(&temp, &path).map_err(|error| error.to_string())?;
    Ok(path)
}

/// A cached frame, if it is still there and still readable.
pub fn read_thumbnail(path: &Path) -> Option<Thumbnail> {
    parse_ppm(&std::fs::read(path).ok()?)
}

#[cfg(test)]
mod tests {
    use super::{ffmpeg_name, is_ffmpeg_executable, parse_ppm, resolve_ffmpeg, thumbnail_key, Thumbnail};
    use crate::model::{MediaInfo, Recording};
    use std::path::Path;

    fn ppm(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut raw = format!("P6\n{width} {height}\n255\n").into_bytes();
        raw.extend_from_slice(pixels);
        raw
    }

    #[test]
    fn a_ppm_header_says_its_own_size_and_the_pixels_become_rgba() {
        let raw = ppm(2, 1, &[10, 20, 30, 40, 50, 60]);
        let frame = parse_ppm(&raw).expect("a valid frame");
        assert_eq!(frame, Thumbnail { width: 2, height: 1, rgba: vec![10, 20, 30, 255, 40, 50, 60, 255] });
    }

    #[test]
    fn a_ppm_with_comments_or_a_short_body_is_refused_instead_of_guessed() {
        let commented = b"P6\n# made by ffmpeg\n1 1\n255\n\xff\x00\x00".to_vec();
        assert_eq!(parse_ppm(&commented).map(|frame| frame.rgba), Some(vec![255, 0, 0, 255]));

        let short = b"P6\n2 2\n255\n\xff\x00\x00".to_vec();
        assert!(parse_ppm(&short).is_none(), "a truncated body is not a frame");
        assert!(parse_ppm(b"P3\n1 1\n255\n0 0 0").is_none(), "only binary PPM is read");
    }

    fn take(path: &str, size: u64, stamp: i64) -> Recording {
        Recording {
            path: path.to_string(),
            file_name: "take.mp4".to_string(),
            ext: ".mp4".to_string(),
            size_bytes: size,
            created_at_ms: 0,
            modified_at_ms: stamp,
            media: Some(MediaInfo::default()),
            probe_error: None,
            app: None,
            title: None,
        }
    }

    #[test]
    fn a_frame_is_cached_per_file_version_not_per_name() {
        let original = take("F:/clips/a.mp4", 100, 1_000);
        let renamed = take("F:/clips/b.mp4", 100, 1_000);
        let rewritten = take("F:/clips/a.mp4", 100, 2_000);

        assert_ne!(thumbnail_key(&original), thumbnail_key(&renamed), "the path is part of the identity");
        assert_ne!(thumbnail_key(&renamed), thumbnail_key(&rewritten), "a rewritten take gets a new frame");
        assert_eq!(thumbnail_key(&original), thumbnail_key(&take("F:/clips/a.mp4", 100, 1_000)));
    }

    #[test]
    fn ffmpeg_is_looked_up_by_name_beside_the_app_then_on_path() {
        // The program is called ffmpeg.exe on Windows and ffmpeg elsewhere.
        let name = ffmpeg_name();
        let dir = tempfile::tempdir().expect("temp");
        let beside = dir.path().join(name);
        std::fs::write(&beside, b"").expect("write");
        assert_eq!(resolve_ffmpeg(None, Some(dir.path()), None), Some(beside.clone()));

        let other = tempfile::tempdir().expect("temp");
        let on_path = other.path().join(name);
        std::fs::write(&on_path, b"").expect("write");
        let path_var = std::env::join_paths([other.path()]).expect("join");
        assert_eq!(resolve_ffmpeg(None, Some(dir.path()), Some(&path_var)), Some(beside));
        assert_eq!(resolve_ffmpeg(None, Some(Path::new("F:/nowhere")), Some(&path_var)), Some(on_path));

        assert!(!is_ffmpeg_executable(Path::new("F:/bin/ffprobe.exe")), "only an ffmpeg is run");
    }
}
