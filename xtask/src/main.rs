//! Build tasks for Takeflow.
//!
//! `cargo run -p xtask -- portable` writes `Takeflow_<version>_x64-portable.zip`
//! holding `takeflow.exe`, `takeflow-mcp.exe` and a short README, plus a
//! `.sha256` beside it in the shape `sha256sum -c` reads.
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
    // Hash what is on disk rather than the buffer, so the file beside the archive
    // always describes the archive itself.
    let checksum = write_checksum(&out)?;
    println!("checksum {}", checksum.display());
    Ok(out)
}

/// Writes `<sha256>  <file name>` next to the archive, the format `sha256sum -c`
/// and its Windows equivalents read back.
fn write_checksum(archive: &Path) -> Result<PathBuf, String> {
    let data = fs::read(archive).map_err(|err| format!("cannot read {} for its checksum: {err}", archive.display()))?;
    let digest = sha256(&data);
    let mut line = String::with_capacity(64 + 2 + 40);
    for byte in digest {
        line.push_str(&format!("{byte:02x}"));
    }
    let name = archive.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
    line.push_str("  ");
    line.push_str(&name);
    line.push('\n');

    let path = archive.with_extension("zip.sha256");
    fs::write(&path, line).map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    Ok(path)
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

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74,
    0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d,
    0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e,
    0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5,
    0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// FIPS 180-4 SHA-256, so packaging stays a zip writer and nothing else.
fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

    let mut message = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for offset in (0..message.len()).step_by(64) {
        let chunk = &message[offset..offset + 64];
        let mut w = [0u32; 64];
        for (index, word) in w.iter_mut().take(16).enumerate() {
            let bytes = &chunk[index * 4..index * 4 + 4];
            *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }

        let mut v = state;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v[7] = v[6];
            v[6] = v[5];
            v[5] = v[4];
            v[4] = v[3].wrapping_add(t1);
            v[3] = v[2];
            v[2] = v[1];
            v[1] = v[0];
            v[0] = t1.wrapping_add(t2);
        }
        for (slot, value) in state.iter_mut().zip(v) {
            *slot = slot.wrapping_add(value);
        }
    }

    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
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

#[cfg(test)]
mod tests {
    use super::sha256;

    fn hex(data: &[u8]) -> String {
        sha256(data).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn sha256_matches_the_published_vectors() {
        assert_eq!(hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    }
}
