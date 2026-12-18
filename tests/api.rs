//! Integration tests that run the nmc binary against a local stub of the
//! NexusMods API (selected via NMC_API_BASE / NMC_GRAPHQL_URL).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Output};

/// Start a stub NexusMods API on a loopback port. Returns the port.
fn spawn_stub() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind stub");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            std::thread::spawn(move || handle(stream));
        }
    });
    port
}

fn handle(mut stream: TcpStream) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; content_length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }

    let path = request_line.split_whitespace().nth(1).unwrap_or("");
    let response = if path == "/v2/graphql" {
        graphql_response(&String::from_utf8_lossy(&body))
    } else {
        (404, "{}".to_string())
    };
    let (status, payload) = response;
    let reason = if status == 200 { "OK" } else { "Not Found" };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
        payload.len()
    )
    .ok();
}

/// Answer a GraphQL request based on the operation in the query text.
fn graphql_response(body: &str) -> (u16, String) {
    let parsed: serde_json::Value = serde_json::from_str(body).expect("stub got non-JSON body");
    let query = parsed["query"].as_str().unwrap_or("");
    let variables = &parsed["variables"];
    let data = if query.contains("query Game") {
        let domain = variables["domain"].as_str().unwrap_or("testgame");
        serde_json::json!({ "game": { "id": 1, "name": "Test Game", "domainName": domain } })
    } else if query.contains("query ModFiles") {
        let mod_id = variables["modId"].as_u64().unwrap_or(0);
        serde_json::json!({ "modFiles": [{
            "fileId": 100,
            "modId": mod_id,
            "name": "Main file",
            "version": "1.0",
            "category": "MAIN",
            "primary": 1,
            "sizeInBytes": 3,
            "uri": format!("mod-{mod_id}.zip"),
            "detectedFileExtension": "zip",
            "date": 1
        }] })
    } else if query.contains("query Mod(") {
        let mod_id = variables["modId"].as_u64().unwrap_or(0);
        serde_json::json!({ "mod": {
            "modId": mod_id,
            "name": format!("Stub Mod {mod_id}"),
            "version": "1.0",
            "author": "tester",
            "summary": "a stub mod",
            "pictureUrl": null,
            "adultContent": false,
            "status": "published"
        } })
    } else if query.contains("query Collection") {
        let slug = variables["slug"].as_str().unwrap_or("testcol");
        serde_json::json!({ "collection": {
            "id": 1,
            "slug": slug,
            "name": "Stub Collection",
            "game": { "domainName": "testgame" },
            "latestPublishedRevision": {
                "revisionNumber": 1,
                "modFiles": [{
                    "optional": false,
                    "file": {
                        "fileId": 100,
                        "modId": 42,
                        "name": "Main file",
                        "version": "1.0",
                        "category": "MAIN",
                        "sizeInBytes": "3",
                        "uri": "mod-42.zip",
                        "mod": { "name": "Stub Mod 42" }
                    }
                }]
            }
        } })
    } else {
        return (200, serde_json::json!({ "errors": [{ "message": "unknown query" }] }).to_string());
    };
    (200, serde_json::json!({ "data": data }).to_string())
}

/// Run nmc against the stub, with an isolated HOME so no real credentials or
/// metadata cache leak into the test.
fn run(args: &[&str], cwd: &Path, port: u16, home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nmc"))
        .args(args)
        .current_dir(cwd)
        .env("NMC_API_BASE", format!("http://127.0.0.1:{port}/v1"))
        .env("NMC_GRAPHQL_URL", format!("http://127.0.0.1:{port}/v2/graphql"))
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env_remove("NMC_API_KEY")
        .env_remove("NEXUS_API_KEY")
        .env_remove("NEXUSMODS_COOKIES")
        .output()
        .expect("failed to run nmc")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn add_show_lock_and_update_check_against_a_stub_api() {
    let port = spawn_stub();
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();

    let output = run(
        &["init", "--game", "testgame", "--name", "test"],
        dir.path(),
        port,
        home.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));

    // Add a mod by bare id: the stub serves its info and file list.
    let output = run(&["add", "42"], dir.path(), port, home.path());
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(manifest.contains("id = 42"), "{manifest}");
    assert!(manifest.contains("direct = true"), "{manifest}");

    // Add a collection: the stub's revision pins file 100 of mod 42.
    let output = run(&["add", "testcol"], dir.path(), port, home.path());
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(manifest.contains("slug = \"testcol\""), "{manifest}");

    // The mod shows up with its stubbed name.
    let output = run(&["show", "--no-pager"], dir.path(), port, home.path());
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("Stub Mod 42"), "{}", stdout(&output));

    // An offline lock records the archive path and no checksum.
    let output = run(&["lock", "--no-download"], dir.path(), port, home.path());
    assert!(output.status.success(), "{}", stderr(&output));
    let lock: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("nmc.lock")).unwrap()).unwrap();
    assert_eq!(lock["version"], 1);
    assert_eq!(lock["mods"][0]["files"][0]["file_id"], 100);
    assert_eq!(
        lock["mods"][0]["files"][0]["archive"],
        ".nmc/downloads/42/100-mod-42.zip"
    );
    assert!(lock["mods"][0]["files"][0]["blake3"].is_null());

    // The lock is current right after writing it...
    let output = run(&["lock", "--check"], dir.path(), port, home.path());
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("up to date"), "{}", stdout(&output));

    // ...and `update --check` reports that nothing changed.
    let output = run(&["update", "--check"], dir.path(), port, home.path());
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("Everything is up to date"),
        "{}",
        stdout(&output)
    );

    // Editing the manifest makes the lock stale, and `lock --check` fails.
    let manifest_path = dir.path().join("nmc.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    std::fs::write(&manifest_path, manifest.replace("name = \"test\"", "name = \"renamed\"")).unwrap();
    let output = run(&["lock", "--check"], dir.path(), port, home.path());
    assert!(!output.status.success());
    assert!(stderr(&output).contains("does not match"), "{}", stderr(&output));
}
