//! Build tasks for Takeflow.
//!
//! Two packaging targets, both defined here in Rust:
//!
//! * `cargo run -p xtask -- installer` writes an NSIS script for the current
//!   workspace version and runs `makensis` on it.
//! * `cargo run -p xtask -- portable` writes a portable `.zip` holding
//!   `takeflow.exe`, `takeflow-mcp.exe` and a short README. It needs no extra
//!   tooling at all, so a machine with only Cargo can produce it.
//!
//! The generated NSIS script goes to the temp directory, so a packaging run
//! leaves only the artifacts beside the binaries. Both targets read the version
//! from `[workspace.package]`, so an artifact cannot drift from the binaries.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use chrono::{Datelike, Timelike};

const USAGE: &str = "usage: cargo run -p xtask -- <installer|portable> [--source DIR] [--out-dir DIR] [--makensis EXE]";

/// Filled in by [`write_script`]: the binaries, the icon, the version and the
/// output path, all absolute so the script does not depend on a working directory.
const SCRIPT: &str = r#"Unicode True

!include "MUI2.nsh"

Name "Takeflow"
OutFile "@OUTFILE@"
InstallDir "$LOCALAPPDATA\Programs\Takeflow"
InstallDirRegKey HKCU "Software\Takeflow" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show

!define MUI_ICON "@ICON@"
!define MUI_UNICON "@ICON@"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Takeflow (required)" SEC_MAIN
  SectionIn RO
  SetOutPath "$INSTDIR"
  ; Per-user install: shortcuts and the registry belong to the person running it.
  SetShellVarContext current

  File "@SOURCE@\takeflow.exe"
  File "@SOURCE@\takeflow-mcp.exe"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortCut "$SMPROGRAMS\Takeflow.lnk" "$INSTDIR\takeflow.exe"
  CreateShortCut "$DESKTOP\Takeflow.lnk" "$INSTDIR\takeflow.exe"

  WriteRegStr HKCU "Software\Takeflow" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "DisplayName" "Takeflow"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "DisplayVersion" "@VERSION@"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "Publisher" "Takeflow"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "DisplayIcon" "$INSTDIR\takeflow.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "NoRepair" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow" "EstimatedSize" 12000
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$INSTDIR\takeflow.exe"
  Delete "$INSTDIR\takeflow-mcp.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Takeflow.lnk"
  Delete "$DESKTOP\Takeflow.lnk"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeflow"
  DeleteRegKey HKCU "Software\Takeflow"
SectionEnd
"#;

/// What a portable build tells the person who unzips it.
const PORTABLE_README: &str = "Takeflow {version} - portable build

Unzip anywhere and run takeflow.exe. Nothing is installed: no shortcuts, no
registry entries. The only state Takeflow keeps is its settings file under
%APPDATA%\\Takeflow, which the app writes the first time you open a folder.

takeflow-mcp.exe is the MCP server for agents. It speaks MCP over stdio, so
point your client at this file, for example:

  { \"mcpServers\": { \"takeflow\": { \"command\": \"<this folder>\\\\takeflow-mcp.exe\" } } }

Video metadata needs ffprobe on PATH. Without it, recordings still list; the
resolution, frame rate and length columns stay blank.

This build is unsigned, so SmartScreen may ask once before the first launch.
";

struct Options {
    source: PathBuf,
    out_dir: PathBuf,
    makensis: Option<PathBuf>,
    version: String,
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let task = args.next();
    let rest: Vec<String> = args.collect();

    let result = match task.as_deref() {
        Some("installer") => installer(&rest),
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

fn installer(raw: &[String]) -> Result<PathBuf, String> {
    let options = Options::parse(raw)?;
    let out = options.out_dir.join(format!("Takeflow_{}_x64-setup.exe", options.version));
    let icon = workspace_root().join("assets").join("icons").join("icon.ico");
    if !icon.is_file() {
        return Err(format!("installer icon is missing at {}", icon.display()));
    }

    let script_path = write_script(&options.source, &icon, &out, &options.version)?;
    let makensis = makensis_path(options.makensis)?;

    println!("installer: {} {}", makensis.display(), options.version);
    let status = Command::new(&makensis).arg("-V2").arg(&script_path).status().map_err(|err| format!("cannot run {}: {err}", makensis.display()))?;
    if !status.success() {
        return Err(format!("makensis failed ({status}) on {}", script_path.display()));
    }
    if !out.is_file() {
        return Err(format!("makensis ran but {} is missing", out.display()));
    }

    Ok(out)
}

/// A zip with both binaries and a README, written by hand so packaging needs no
/// crate and no external archiver: store-only entries, which every unzipper reads.
fn portable(raw: &[String]) -> Result<PathBuf, String> {
    let options = Options::parse(raw)?;
    let out = options.out_dir.join(format!("Takeflow_{}_x64-portable.zip", options.version));

    let entries = [
        ("takeflow.exe", read_binary(&options.source, "takeflow.exe")?),
        ("takeflow-mcp.exe", read_binary(&options.source, "takeflow-mcp.exe")?),
        ("README.txt", PORTABLE_README.replace("{version}", &options.version).into_bytes()),
    ];

    write_zip(&out, &entries)?;
    Ok(out)
}

fn read_binary(source: &Path, name: &str) -> Result<Vec<u8>, String> {
    let path = source.join(name);
    fs::read(&path).map_err(|err| format!("cannot read {} ({err}): run `cargo build --release -p takeflow -p takeflow-mcp` first", path.display()))
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask does not sit inside the workspace").to_path_buf()
}

impl Options {
    fn parse(raw: &[String]) -> Result<Self, String> {
        let root = workspace_root();
        let mut source: Option<PathBuf> = None;
        let mut out_dir: Option<PathBuf> = None;
        let mut makensis: Option<PathBuf> = None;

        let mut i = 0;
        while i < raw.len() {
            let flag = raw[i].as_str();
            let value = raw.get(i + 1).ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))?;
            match flag {
                "--source" => source = Some(PathBuf::from(value)),
                "--out-dir" => out_dir = Some(PathBuf::from(value)),
                "--makensis" => makensis = Some(PathBuf::from(value)),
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
                return Err(format!("{} is missing: run `cargo build --release -p takeflow -p takeflow-mcp` first", path.display()));
            }
        }

        Ok(Self { source, out_dir, makensis, version: workspace_version(&root.join("Cargo.toml"))? })
    }
}

fn write_script(source: &Path, icon: &Path, out: &Path, version: &str) -> Result<PathBuf, String> {
    let script = SCRIPT
        .replace("@VERSION@", version)
        .replace("@SOURCE@", &windows_path(source))
        .replace("@ICON@", &windows_path(icon))
        .replace("@OUTFILE@", &windows_path(out));

    let dir = env::temp_dir().join("takeflow-installer");
    fs::create_dir_all(&dir).map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    let path = dir.join("takeflow.nsi");
    fs::write(&path, script).map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    Ok(path)
}

/// NSIS wants backslashes; `Path::display` uses them on Windows already, but the
/// replace keeps a Linux or macOS dry run from writing a script with `/` in it.
fn windows_path(path: &Path) -> String {
    path.display().to_string().replace('/', "\\")
}

fn makensis_path(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        return if path.is_file() { Ok(path) } else { Err(format!("{} is not a file", path.display())) };
    }

    if let Some(path) = env::var_os("MAKENSIS").map(PathBuf::from) {
        if path.is_file() {
            return Ok(path);
        }
    }

    let candidates = [PathBuf::from(r"C:\Program Files (x86)\NSIS\makensis.exe"), PathBuf::from(r"C:\Program Files\NSIS\makensis.exe")];
    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    let on_path = Command::new("makensis").arg("-VERSION").output().map(|output| output.status.success()).unwrap_or(false);
    if on_path {
        return Ok(PathBuf::from("makensis"));
    }

    Err("makensis not found: install NSIS, put it on PATH, or pass --makensis".to_string())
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
