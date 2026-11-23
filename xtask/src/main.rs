//! Build tasks for Takeflow.
//!
//! `cargo run -p xtask -- portable` writes `Takeflow_<version>_x64-portable.zip`
//! holding `takeflow.exe`, `takeflow-mcp.exe` and a short README.
//!
//! Packaging needs nothing but Cargo. The task builds both binaries, writes the
//! zip here store-only, so no archiver and no installer toolchain is involved,
//! and the version comes from `[workspace.package]` so an artifact cannot drift
//! from the binaries.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use chrono::{Datelike, Timelike};

const USAGE: &str = "usage: cargo run -p xtask -- portable [--source DIR] [--out-dir DIR]";

/// What a portable build tells the person who unzips it.
const PORTABLE_README: &str = "Takeflow {version} - portable build

Unzip anywhere and run takeflow.exe. Nothing is installed: no shortcuts, no
registry entries. The only state Takeflow keeps is its settings file under
%APPDATA%\\Takeflow, which the app writes the first time you open a folder.

takeflow-mcp.exe is the MCP server for agents. It speaks MCP over stdio, so
point your client at this file, for example:

  { \"mcpServers\": { \"takeflow\": { \"command\": \"<this folder>\\\\takeflow-mcp.exe\" } } }

Video metadata needs ffprobe: put ffprobe.exe in this folder, next to
takeflow.exe, or install it on PATH. Without it, recordings still list; the
resolution, frame rate and length columns stay blank.

This build is unsigned, so SmartScreen may ask once before the first launch.
";

struct Options {
    source: PathBuf,
    out_dir: PathBuf,
    version: String,
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let task = args.next();
    let rest: Vec<String> = args.collect();

    let result = match task.as_deref() {
        Some("portable") => portable(&rest),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    match result {
        Ok(path) => {
            println!("built {}", path.display());
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn portable(raw: &[String]) -> Result<PathBuf, String> {
    let options = Options::parse(raw)?;
    let out = options.out_dir.join(format!("Takeflow_{}_x64-portable.zip", options.version));

    // Build here rather than trusting what happens to sit in target/release:
    // `cargo build -p takeflow` does not touch takeflow-mcp.exe, so a stale MCP
    // server could ship in a zip named after the new version.
    build_binaries()?;

    let entries = [
        ("takeflow.exe", read_binary(&options.source, "takeflow.exe")?),
        ("takeflow-mcp.exe", read_binary(&options.source, "takeflow-mcp.exe")?),
        ("README.txt", PORTABLE_README.replace("{version}", &options.version).into_bytes()),
    ];

    write_zip(&out, &entries)?;
    Ok(out)
}

fn build_binaries() -> Result<(), String> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(&cargo)
        .args(["build", "--release", "-p", "takeflow", "-p", "takeflow-mcp"])
        .current_dir(workspace_root())
        .status()
        .map_err(|err| format!("cannot run cargo ({err})"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo build --release failed ({status})"))
    }
}

fn read_binary(source: &Path, name: &str) -> Result<Vec<u8>, String> {
    let path = source.join(name);
    fs::read(&path).map_err(|err| format!("cannot read {} even after a release build ({err})", path.display()))
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask does not sit inside the workspace").to_path_buf()
}

impl Options {
    fn parse(raw: &[String]) -> Result<Self, String> {
        let root = workspace_root();
        let mut source: Option<PathBuf> = None;
        let mut out_dir: Option<PathBuf> = None;

        let mut i = 0;
        while i < raw.len() {
            let flag = raw[i].as_str();
            let value = raw.get(i + 1).ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))?;
            match flag {
                "--source" => source = Some(PathBuf::from(value)),
                "--out-dir" => out_dir = Some(PathBuf::from(value)),
                other => return Err(format!("unknown argument {other}\n{USAGE}")),
            }
            i += 2;
        }

        let source = source.unwrap_or_else(|| match env::var_os("CARGO_TARGET_DIR") {
            Some(dir) => PathBuf::from(dir).join("release"),
            None => root.join("target").join("release"),
        });
        let out_dir = out_dir.unwrap_or_else(|| root.join("packaging").join("windows"));
        fs::create_dir_all(&out_dir).map_err(|err| format!("cannot create {}: {err}", out_dir.display()))?;

        for binary in ["takeflow.exe", "takeflow-mcp.exe"] {
            let path = source.join(binary);
            if !path.is_file() {
                return Err(format!("{} is missing: a release build should have written it, check CARGO_TARGET_DIR and --source", path.display()));
            }
        }

        Ok(Self { source, out_dir, version: workspace_version(&root.join("Cargo.toml"))? })
    }
}

/// Reads `version` out of `[workspace.package]`, so a package cannot drift from
/// the binaries the way a hard-coded string would.
fn workspace_version(manifest: &Path) -> Result<String, String> {
    let text = fs::read_to_string(manifest).map_err(|err| format!("cannot read {}: {err}", manifest.display()))?;
    let mut in_workspace_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_workspace_package = line == "[workspace.package]";
            continue;
        }
        if in_workspace_package {
            if let Some(value) = line.strip_prefix("version") {
                if let Some(value) = value.trim_start().strip_prefix('=') {
                    return Ok(value.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    Err(format!("no [workspace.package] version in {}", manifest.display()))
}

fn write_zip(path: &Path, entries: &[(&str, Vec<u8>)]) -> Result<(), String> {
    let (time, date) = dos_timestamp();
    let mut archive = Vec::new();
    let mut central = Vec::new();

    for (name, data) in entries {
        let offset = archive.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;

        put_u32(&mut archive, LOCAL_HEADER);
        put_u16(&mut archive, 20);
        put_u16(&mut archive, 0);
        put_u16(&mut archive, STORE);
        put_u16(&mut archive, time);
        put_u16(&mut archive, date);
        put_u32(&mut archive, crc);
        put_u32(&mut archive, size);
        put_u32(&mut archive, size);
        put_u16(&mut archive, name.len() as u16);
        put_u16(&mut archive, 0);
        archive.extend_from_slice(name.as_bytes());
        archive.extend_from_slice(data);

        put_u32(&mut central, CENTRAL_HEADER);
        put_u16(&mut central, 20);
        put_u16(&mut central, 20);
        put_u16(&mut central, 0);
        put_u16(&mut central, STORE);
        put_u16(&mut central, time);
        put_u16(&mut central, date);
        put_u32(&mut central, crc);
        put_u32(&mut central, size);
        put_u32(&mut central, size);
        put_u16(&mut central, name.len() as u16);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u32(&mut central, 0);
        put_u32(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }

    let central_offset = archive.len() as u32;
    let central_size = central.len() as u32;
    archive.extend_from_slice(&central);

    put_u32(&mut archive, END_OF_CENTRAL);
    put_u16(&mut archive, 0);
    put_u16(&mut archive, 0);
    put_u16(&mut archive, entries.len() as u16);
    put_u16(&mut archive, entries.len() as u16);
    put_u32(&mut archive, central_size);
    put_u32(&mut archive, central_offset);
    put_u16(&mut archive, 0);

    fs::write(path, archive).map_err(|err| format!("cannot write {}: {err}", path.display()))
}

const LOCAL_HEADER: u32 = 0x0403_4b50;
const CENTRAL_HEADER: u32 = 0x0201_4b50;
const END_OF_CENTRAL: u32 = 0x0605_4b50;
/// Method 0: stored, so no compressor has to agree with this file.
const STORE: u16 = 0;

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// MS-DOS time and date, which is what a zip header carries.
fn dos_timestamp() -> (u16, u16) {
    let now = chrono::Local::now();
    let time = ((now.hour() as u16) << 11) | ((now.minute() as u16) << 5) | (now.second() as u16 / 2);
    let date = (((now.year() - 1980) as u16) << 9) | ((now.month() as u16) << 5) | now.day() as u16;
    (time, date)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
