//! Build tasks for Takeflow.
//!
//! `cargo run -p xtask -- installer` writes the NSIS script for the current
//! workspace version and runs `makensis` on it. The installer definition lives in
//! this Rust file so the repository has one implementation language: no `.nsi`
//! file to keep in step with the version, and nothing else for a language
//! breakdown to report.
//!
//! The generated script is written next to nothing that is tracked: it goes into
//! the temp directory, so a build leaves only the installer beside the binaries.
//!
//! `--source` defaults to `$CARGO_TARGET_DIR/release` when that is set, which keeps
//! a redirected build directory working without an extra flag.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: cargo run -p xtask -- installer [--source DIR] [--out-dir DIR] [--makensis EXE]";

/// Filled in by [`write_script`]: the two binaries, the icon, the version and the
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

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("installer") => {
            let rest: Vec<String> = args.collect();
            match installer(&rest) {
                Ok(path) => {
                    println!("installer: {}", path.display());
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("installer: {message}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn installer(raw: &[String]) -> Result<PathBuf, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().ok_or("xtask does not sit inside the workspace")?.to_path_buf();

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
    let version = workspace_version(&root.join("Cargo.toml"))?;

    for binary in ["takeflow.exe", "takeflow-mcp.exe"] {
        let path = source.join(binary);
        if !path.is_file() {
            return Err(format!("{} is missing: run `cargo build --release -p takeflow -p takeflow-mcp` first", path.display()));
        }
    }

    fs::create_dir_all(&out_dir).map_err(|err| format!("cannot create {}: {err}", out_dir.display()))?;
    let out = out_dir.join(format!("Takeflow_{version}_x64-setup.exe"));

    let icon = root.join("assets").join("icons").join("icon.ico");
    if !icon.is_file() {
        return Err(format!("installer icon is missing at {}", icon.display()));
    }

    let script_path = write_script(&source, &icon, &out, &version)?;
    let makensis = makensis_path(makensis)?;

    println!("installer: {} {version}", makensis.display());
    let status = Command::new(&makensis).arg("-V2").arg(&script_path).status().map_err(|err| format!("cannot run {}: {err}", makensis.display()))?;
    if !status.success() {
        return Err(format!("makensis failed ({status}) on {}", script_path.display()));
    }
    if !out.is_file() {
        return Err(format!("makensis ran but {} is missing", out.display()));
    }

    Ok(out)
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

/// Reads `version` out of `[workspace.package]`, so the installer cannot drift
/// from the binaries the way a hard-coded string would.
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
