use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

use serde_json::{json, Value};

struct Session {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<std::process::ChildStdout>,
}

impl Session {
    fn start() -> (Session, tempfile::TempDir) {
        let temp = tempfile::tempdir().expect("temp dir");
        let recordings = temp.path().join("recordings");
        fs::create_dir(&recordings).expect("mkdir");
        fs::write(recordings.join("OBS take one.mp4"), b"one").expect("write");
        fs::write(recordings.join("OBS take two.mkv"), b"two").expect("write");
        fs::write(recordings.join("notes.txt"), b"notes").expect("write");

        let mut child = Command::new(env!("CARGO_BIN_EXE_takeflow-mcp"))
            .env("TAKEFLOW_CONFIG_DIR", temp.path().join("config"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn mcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        (Session { child, stdin, reader: BufReader::new(stdout) }, temp)
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin, "{}", message).expect("write request");
        self.stdin.flush().expect("flush");
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read response");
        assert!(!line.trim().is_empty(), "server wrote an empty line");
        serde_json::from_str(line.trim()).unwrap_or_else(|error| panic!("invalid JSON {error}: {line}"))
    }

    fn request(&mut self, id: i64, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        self.receive()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text_of(response: &Value) -> String {
    response["result"]["content"]
        .as_array()
        .map(|parts| parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

#[test]
fn initialize_tools_and_full_rename_flow() {
    let (mut session, temp) = Session::start();
    let recordings = temp.path().join("recordings");

    let initialize =
        session.request(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
    assert_eq!(initialize["result"]["serverInfo"]["name"], "takeflow");
    assert_eq!(initialize["result"]["protocolVersion"], "2025-06-18");
    session.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }));

    let tools = session.request(2, "tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"].as_array().expect("tools array").iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert_eq!(
        names,
        vec![
            "takeflow_get_settings",
            "takeflow_set_settings",
            "takeflow_scan",
            "takeflow_preview_rename",
            "takeflow_rename",
            "takeflow_history",
            "takeflow_undo"
        ]
    );

    // What the scan promises is built from the core, not from a summary kept here.
    let tools = tools["result"]["tools"].as_array().expect("tools array");
    let description = tools.iter().find(|tool| tool["name"] == "takeflow_scan").expect("scan tool")["description"].as_str().expect("desc");
    assert!(description.contains(&takeflow_core::video_extensions_phrase()), "{description}");
    assert!(description.contains(takeflow_core::SESSION_GROUPING), "{description}");

    let settings = session.request(
        3,
        "tools/call",
        json!({
            "name": "takeflow_set_settings",
            "arguments": {
                "folder": recordings.to_string_lossy(),
                "gapMinutes": 15,
                "nameTemplate": "{n}",
                "numbering": "global"
            }
        }),
    );
    assert!(text_of(&settings).contains("Saved."), "{settings}");

    let scan = session.request(4, "tools/call", json!({ "name": "takeflow_scan", "arguments": {} }));
    let scan_text = text_of(&scan);
    assert!(scan_text.contains("videos: 2"), "{scan_text}");
    assert!(scan_text.contains("non-video entries skipped"), "{scan_text}");

    let preview = session.request(5, "tools/call", json!({ "name": "takeflow_preview_rename", "arguments": {} }));
    let preview_text = text_of(&preview);
    assert!(preview_text.contains("1.mp4"), "{preview_text}");
    assert!(preview_text.contains("Nothing has been renamed yet."), "{preview_text}");

    let unconfirmed = session.request(6, "tools/call", json!({ "name": "takeflow_rename", "arguments": {} }));
    assert_eq!(unconfirmed["result"]["isError"], Value::Bool(true), "{unconfirmed}");
    assert!(text_of(&unconfirmed).contains("confirm"));

    let renamed = session.request(7, "tools/call", json!({ "name": "takeflow_rename", "arguments": { "confirm": true } }));
    let renamed_text = text_of(&renamed);
    assert!(renamed_text.contains("2 renamed"), "{renamed_text}");

    let mut files: Vec<String> = fs::read_dir(&recordings).expect("read dir").flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
    files.sort();
    assert_eq!(files, vec!["1.mp4", "2.mkv", "notes.txt"]);
    assert_eq!(fs::read(recordings.join("1.mp4")).expect("read"), b"one");
    assert!(files.iter().all(|name| !name.starts_with(".takeflow-tmp-")), "temporary files left behind: {files:?}");

    // A rename the server made is recorded, and the way back needs the same
    // explicit confirmation the rename did.
    let history = session.request(8, "tools/call", json!({ "name": "takeflow_history", "arguments": {} }));
    assert!(text_of(&history).contains("1 recorded rename"), "{history}");

    let unconfirmed_undo = session.request(9, "tools/call", json!({ "name": "takeflow_undo", "arguments": {} }));
    assert_eq!(unconfirmed_undo["result"]["isError"], Value::Bool(true), "{unconfirmed_undo}");
    assert!(text_of(&unconfirmed_undo).contains("confirm"));

    let undone = session.request(10, "tools/call", json!({ "name": "takeflow_undo", "arguments": { "confirm": true } }));
    assert!(text_of(&undone).contains("2 restored"), "{undone}");
    let files: Vec<String> = fs::read_dir(&recordings).expect("read dir").flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
    assert!(files.contains(&"OBS take one.mp4".to_string()), "{files:?}");
    assert!(files.contains(&"OBS take two.mkv".to_string()), "{files:?}");
}

#[test]
fn tools_resolve_a_folder_preset_like_the_window() {
    let (mut session, temp) = Session::start();
    let recordings = temp.path().join("recordings");
    let folder = recordings.to_string_lossy().to_string();

    // A settings file as the window writes one: a global template plus a preset
    // for this folder. The MCP server has to pick the preset.
    let config = temp.path().join("config");
    fs::create_dir_all(&config).expect("config dir");
    let mut presets = serde_json::Map::new();
    presets.insert(takeflow_core::folder_key(&folder), json!({ "nameTemplate": "preset {n}" }));
    let settings = json!({
        "folder": folder,
        "gapMinutes": 15,
        "nameTemplate": "global {n}",
        "numbering": "global",
        "presets": presets
    });
    fs::write(config.join("config.json"), settings.to_string()).expect("write config");

    session.request(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} }));

    let settings_text = text_of(&session.request(2, "tools/call", json!({ "name": "takeflow_get_settings", "arguments": {} })));
    assert!(settings_text.contains("nameTemplate: preset {n}"), "{settings_text}");
    assert!(settings_text.contains("globalTemplate: global {n}"), "{settings_text}");
    assert!(settings_text.contains("templateScope: folder preset"), "{settings_text}");

    let preview_text = text_of(&session.request(3, "tools/call", json!({ "name": "takeflow_preview_rename", "arguments": {} })));
    assert!(preview_text.contains("preset 1.mp4"), "{preview_text}");
    assert!(preview_text.contains("preset 2.mkv"), "{preview_text}");
    assert!(!preview_text.contains("global "), "{preview_text}");

    // An explicit template still wins over the preset.
    let override_text =
        text_of(&session.request(4, "tools/call", json!({ "name": "takeflow_preview_rename", "arguments": { "nameTemplate": "override {n}" } })));
    assert!(override_text.contains("override 1.mp4"), "{override_text}");

    let renamed_text = text_of(&session.request(5, "tools/call", json!({ "name": "takeflow_rename", "arguments": { "confirm": true } })));
    assert!(renamed_text.contains("2 renamed"), "{renamed_text}");

    let mut files: Vec<String> = fs::read_dir(&recordings).expect("read dir").flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
    files.sort();
    assert_eq!(files, vec!["notes.txt", "preset 1.mp4", "preset 2.mkv"]);
}

// A hardcoded server version told agents about a build that never existed, so
// both surfaces that name the version have to match the crate's.
#[test]
fn the_server_reports_the_crate_version() {
    let (mut session, _temp) = Session::start();
    let version = env!("CARGO_PKG_VERSION");

    let initialize = session.request(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} }));
    assert_eq!(initialize["result"]["serverInfo"]["version"], version, "{initialize}");

    let settings_text = text_of(&session.request(2, "tools/call", json!({ "name": "takeflow_get_settings", "arguments": {} })));
    assert!(settings_text.contains(&format!("version: {version}")), "{settings_text}");
}

#[test]
fn unknown_methods_return_a_jsonrpc_error() {
    let (mut session, _temp) = Session::start();
    session.request(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} }));
    let response = session.request(2, "does/not/exist", json!({}));
    assert_eq!(response["error"]["code"], -32601);
}
