use std::path::Path;
use std::process::Command;

fn nmc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nmc"))
}

fn run(args: &[&str], cwd: &Path) -> std::process::Output {
    nmc()
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to run nmc")
}

fn complete(shell: &str, args: &[&str], cwd: &Path, index: usize) -> std::process::Output {
    nmc()
        .arg("--")
        .args(args)
        .current_dir(cwd)
        .env("COMPLETE", shell)
        .env("_CLAP_COMPLETE_INDEX", index.to_string())
        .output()
        .expect("failed to complete nmc arguments")
}

#[test]
fn completions_are_generated_for_supported_shells() {
    let dir = tempfile::tempdir().unwrap();

    for (shell, marker) in [
        ("bash", "_clap_complete_nmc"),
        ("elvish", "edit:completion:arg-completer[nmc]"),
        ("fish", "complete --keep-order --exclusive --command nmc"),
        ("powershell", "Register-ArgumentCompleter"),
        ("zsh", "#compdef nmc"),
    ] {
        let output = run(&["completions", shell], dir.path());
        assert!(
            output.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("nmc"), "{shell}: {stdout}");
        assert!(stdout.contains(marker), "{shell}: {stdout}");
        assert!(stdout.contains("COMPLETE"), "{shell}: {stdout}");
    }
}

#[test]
fn add_and_show_expose_download_controls() {
    let dir = tempfile::tempdir().unwrap();

    for (args, flag) in [
        (["add", "--help"], "--download"),
        (["show", "--help"], "--offline"),
    ] {
        let output = run(&args, dir.path());
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains(flag), "{args:?}: {stdout}");
    }
}

#[test]
fn completions_reject_an_unsupported_shell() {
    let dir = tempfile::tempdir().unwrap();

    let output = run(&["completions", "unknown"], dir.path());

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("invalid value 'unknown'"), "{stderr}");
    assert!(
        stderr.contains("bash") && stderr.contains("zsh"),
        "{stderr}"
    );
}

fn write_completion_project(dir: &Path) {
    std::fs::write(
        dir.join("nmc.toml"),
        r#"
[project]
name = "test"
game = "baldursgate3"

[[collections]]
slug = "abc123"
revision = 2
name = "Example Collection"
mod_order = [1234]

[[mods]]
id = 1234
name = "Example Mod"
direct = true
file_ids = [42]

[[mods]]
id = 5678
name = "Other Mod"
direct = true
file_ids = [99]

[files.42]
strip_levels = 1
"#,
    )
    .unwrap();
}

#[test]
fn dynamic_completions_include_static_commands() {
    let dir = tempfile::tempdir().unwrap();
    let output = complete("bash", &["nmc", ""], dir.path(), 1);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for command in ["init", "add", "remove", "files", "completions"] {
        assert!(stdout.contains(command), "{command}: {stdout}");
    }
}

#[test]
fn dynamic_completions_use_project_targets_and_honor_project_path() {
    let dir = tempfile::tempdir().unwrap();
    write_completion_project(dir.path());

    let output = complete("bash", &["nmc", "remove", ""], dir.path(), 2);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for target in ["1234", "5678", "abc123"] {
        assert!(stdout.contains(target), "{target}: {stdout}");
    }

    let output = complete("bash", &["nmc", "files", "config", ""], dir.path(), 3);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for mod_id in ["1234", "5678"] {
        assert!(stdout.contains(mod_id), "{mod_id}: {stdout}");
    }
    assert!(!stdout.contains("abc123"), "{stdout}");

    let output = complete("bash", &["nmc", "remove", "12"], dir.path(), 2);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1234"), "{stdout}");
    assert!(!stdout.contains("5678"), "{stdout}");
    assert!(!stdout.contains("abc123"), "{stdout}");

    let outside = tempfile::tempdir().unwrap();
    let project = dir.path().to_string_lossy().into_owned();
    let output = complete(
        "bash",
        &["nmc", "-C", &project, "remove", ""],
        outside.path(),
        4,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1234"), "{stdout}");
    assert!(stdout.contains("abc123"), "{stdout}");
}

#[test]
fn dynamic_completions_use_manifest_file_ids() {
    let dir = tempfile::tempdir().unwrap();
    write_completion_project(dir.path());

    let output = complete(
        "fish",
        &["nmc", "files", "config", "1234", "--file", ""],
        dir.path(),
        5,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("42\tExample Mod"), "{stdout}");
    assert!(stdout.contains("99\tOther Mod"), "{stdout}");
}

#[test]
fn dynamic_completions_use_lock_only_file_metadata() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.lock"),
        serde_json::to_string(&serde_json::json!({
            "version": 1,
            "generated_at": 0,
            "game": "baldursgate3",
            "mods": [{
                "id": 1234,
                "name": "Locked Mod",
                "files": [{
                    "file_id": 42,
                    "name": "Main file",
                    "file_name": "main.zip"
                }]
            }]
        }))
        .unwrap(),
    )
    .unwrap();

    let output = complete(
        "fish",
        &["nmc", "files", "config", "1234", "--file", ""],
        dir.path(),
        5,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("42\tLocked Mod — Main file"), "{stdout}");
}

#[test]
fn dynamic_game_completion_uses_the_current_project_offline() {
    let dir = tempfile::tempdir().unwrap();
    write_completion_project(dir.path());

    let output = nmc()
        .arg("--")
        .args(["nmc", "init", "--game", ""])
        .current_dir(dir.path())
        .env("COMPLETE", "fish")
        .env("NEXUS_API_KEY", "")
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_CACHE_HOME", dir.path().join("cache"))
        .output()
        .expect("failed to complete game domains");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("baldursgate3\tCurrent project"), "{stdout}");
}

#[test]
fn init_creates_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(
        &[
            "init",
            "--game",
            "baldursgate3",
            "--name",
            "test",
            "--target",
            "mods",
        ],
        dir.path(),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(dir.path().join("nmc.toml").is_file());
    assert!(dir.path().join(".nmc/.gitignore").is_file());
}

#[test]
fn show_json_dumps_the_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(
        &["init", "--game", "baldursgate3", "--name", "test"],
        dir.path(),
    );
    assert!(output.status.success());

    let output = run(&["show", "--json", "--no-pager"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(manifest["project"]["name"], "test");
    assert_eq!(manifest["project"]["game"], "baldursgate3");
}

#[test]
fn files_all_lists_archive_contents() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        r#"
[project]
name = "test"
game = "baldursgate3"

[[mods]]
id = 1
name = "Example"
direct = true
file_ids = [10]
"#,
    )
    .unwrap();
    let downloads = dir.path().join(".nmc/downloads/1");
    std::fs::create_dir_all(&downloads).unwrap();
    {
        use std::io::Write;
        let file = std::fs::File::create(downloads.join("mod.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for name in ["Data/file10.txt", "Data/foo.esp", "Data/file2.txt"] {
            writer.start_file(name, options).unwrap();
            writer.write_all(b"x").unwrap();
        }
        writer.finish().unwrap();
    }

    let output = run(&["files", "--all", "--no-pager"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout,
        "Data/file2.txt  (mod 1 Example)\n\
         Data/file10.txt  (mod 1 Example)\n\
         Data/foo.esp  (mod 1 Example)\n"
    );
}

#[test]
fn reset_clears_the_project() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        r#"
[project]
name = "test"
game = "baldursgate3"

[[mods]]
id = 1
name = "Example"
direct = true
"#,
    )
    .unwrap();

    let cache_file = dir.path().join(".nmc/downloads/1/keep.zip");
    std::fs::create_dir_all(cache_file.parent().unwrap()).unwrap();
    std::fs::write(&cache_file, b"keep").unwrap();
    std::fs::write(
        dir.path().join("nmc.lock"),
        serde_json::to_string(&serde_json::json!({
            "version": 1,
            "generated_at": 0,
            "game": "baldursgate3",
            "mods": []
        }))
        .unwrap(),
    )
    .unwrap();

    let output = run(&["reset"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Cached downloads were kept."), "{stdout}");
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(!manifest.contains("Example"), "{manifest}");
    assert_eq!(std::fs::read(cache_file).unwrap(), b"keep");
    assert!(!dir.path().join("nmc.lock").exists());

    let output = run(&["show", "--json", "--no-pager"], dir.path());
    assert!(output.status.success());
    let manifest: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(manifest["project"]["name"], "test");
    assert_eq!(manifest["project"]["game"], "baldursgate3");
    assert!(manifest["mods"].as_array().is_none_or(Vec::is_empty));
    assert!(manifest["collections"].as_array().is_none_or(Vec::is_empty));
}

#[test]
fn incompatible_output_and_configuration_flags_are_rejected() {
    let dir = tempfile::tempdir().unwrap();

    let output = run(&["show", "--json", "--files"], dir.path());
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--json") && stderr.contains("--files"),
        "{stderr}"
    );

    let output = run(
        &["files", "config", "1", "--clear", "--ignore", "docs/*"],
        dir.path(),
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--clear") && stderr.contains("--ignore"),
        "{stderr}"
    );

    let output = run(&["files", "1", "--clear"], dir.path());
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unexpected argument '--clear'"), "{stderr}");
}

#[test]
fn file_flag_requires_a_configuration_directive() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        "[project]\nname = \"test\"\ngame = \"game\"\n",
    )
    .unwrap();

    let output = run(&["files", "config", "1", "--file", "10"], dir.path());

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--file requires"), "{stderr}");
}

#[test]
fn removing_a_mod_makes_the_lock_stale() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        r#"
[project]
name = "test"
game = "game"

[[mods]]
id = 1
direct = true

[[mods]]
id = 2
direct = true
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("nmc.lock"),
        serde_json::to_string(&serde_json::json!({
            "version": 1,
            "generated_at": 0,
            "game": "game",
            "mods": []
        }))
        .unwrap(),
    )
    .unwrap();

    let output = run(&["remove", "2"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(dir.path().join("nmc.lock").is_file());
    let output = run(&["extract", "--no-verify"], dir.path());
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("does not match"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    for args in [vec!["show", "--no-pager"], vec!["update", "--check"]] {
        let output = run(&args, dir.path());
        assert!(!output.status.success(), "{args:?}");
        assert!(
            output.stdout.is_empty(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("does not match"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let output = run(&["show", "--json", "--no-pager"], dir.path());
    assert!(output.status.success());
    let manifest: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mods = manifest["mods"].as_array().unwrap();
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0]["id"], 1);
}

#[test]
fn nested_manifest_does_not_use_an_ancestor_lock() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("inner");
    let nested = inner.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        inner.join("nmc.toml"),
        "[project]\nname = \"inner\"\ngame = \"game\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("nmc.lock"),
        serde_json::to_string(&serde_json::json!({
            "version": 1,
            "generated_at": 0,
            "game": "game",
            "target": "outer-mods",
            "mods": []
        }))
        .unwrap(),
    )
    .unwrap();

    let output = run(&["extract", "--no-verify"], &nested);

    assert!(!output.status.success());
    assert!(!dir.path().join("outer-mods").exists());
    assert!(!inner.join("mods").exists());
}

#[test]
#[allow(clippy::too_many_lines)]
fn unpinned_configuration_requires_trustworthy_file_identity() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        r#"
[project]
name = "test"
game = "game"

[[mods]]
id = 1
name = "Example"
direct = true
"#,
    )
    .unwrap();
    let downloads = dir.path().join(".nmc/downloads/1");
    std::fs::create_dir_all(&downloads).unwrap();
    {
        use std::io::Write;
        let file = std::fs::File::create(downloads.join("42-mod.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("Wrapper/Data/foo.esp", options).unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();
    }

    let output = run(
        &["files", "config", "1", "--strip-levels", "1", "--no-pager"],
        dir.path(),
    );
    assert!(!output.status.success());
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(!manifest.contains("[files"), "{manifest}");

    let output = run(
        &[
            "files",
            "config",
            "1",
            "--file",
            "42",
            "--strip-levels",
            "1",
            "--no-pager",
        ],
        dir.path(),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("strip_levels = 1"), "{stdout}");
    assert!(!stdout.contains("add_level"), "{stdout}");

    let output = run(&["files", "1", "--no-pager"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Data/foo.esp"), "{stdout}");
    assert!(!stdout.contains("Wrapper/Data/foo.esp"), "{stdout}");
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(manifest.contains("[files.42]"), "{manifest}");
    assert!(downloads.join("42-mod.zip.nmc.json").is_file());

    let output = run(
        &[
            "files",
            "config",
            "1",
            "--file",
            "42",
            "--clear",
            "--no-pager",
        ],
        dir.path(),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(!manifest.contains("[files"), "{manifest}");

    let output = run(
        &["files", "config", "1", "--strip-levels", "1", "--no-pager"],
        dir.path(),
    );

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("strip_levels = 1"), "{stdout}");
    assert!(!stdout.contains("add_level"), "{stdout}");

    let output = run(&["files", "1", "--no-pager"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Data/foo.esp"), "{stdout}");
    assert!(!stdout.contains("Wrapper/Data/foo.esp"), "{stdout}");
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(manifest.contains("[files.42]"), "{manifest}");
    assert!(manifest.contains("strip_levels = 1"), "{manifest}");

    let output = run(
        &[
            "files",
            "config",
            "1",
            "--file",
            "999",
            "--strip-levels",
            "1",
            "--no-pager",
        ],
        dir.path(),
    );
    assert!(!output.status.success());
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(!manifest.contains("[files.999]"), "{manifest}");
}

#[test]
fn configuring_one_of_multiple_files_ignores_other_file_identities() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        r#"
[project]
name = "test"
game = "game"

[[mods]]
id = 1
name = "Example"
direct = true
file_ids = [42, 43]
"#,
    )
    .unwrap();
    let downloads = dir.path().join(".nmc/downloads/1");
    std::fs::create_dir_all(&downloads).unwrap();
    for file_id in [42, 43] {
        let name = format!("{file_id}-mod.zip");
        {
            use std::io::Write;
            let file = std::fs::File::create(downloads.join(&name)).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("Wrapper/Data/foo.esp", options).unwrap();
            writer.write_all(b"x").unwrap();
            writer.finish().unwrap();
        }
        std::fs::write(
            downloads.join(format!("{name}.nmc.json")),
            format!(r#"{{"file_id":{file_id},"cache_name":"{name}"}}"#),
        )
        .unwrap();
    }

    let output = run(
        &[
            "files",
            "config",
            "1",
            "--file",
            "42",
            "--strip-levels",
            "1",
            "--no-pager",
        ],
        dir.path(),
    );

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(manifest.contains("[files.42]"), "{manifest}");
    assert!(!manifest.contains("[files.43]"), "{manifest}");
}

#[test]
fn clearing_file_options_does_not_require_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        r#"
[project]
name = "test"
game = "game"

[[mods]]
id = 1
name = "Example"
direct = true
file_ids = [42]

[files.42]
strip_levels = 1
"#,
    )
    .unwrap();

    let output = run(
        &["files", "config", "1", "--clear", "--no-pager"],
        dir.path(),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(!manifest.contains("[files"), "{manifest}");
}

#[test]
fn show_sanitizes_manifest_text() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        "[project]\nname = \"bad\\u001b[31m\"\ngame = \"game\"\n",
    )
    .unwrap();

    let output = run(&["show", "--no-pager"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains('\x1b'), "{stdout:?}");
    assert!(stdout.contains("Mods (load order, 0 total):"), "{stdout}");
}

#[test]
fn default_file_options_are_not_written() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        r#"
[project]
name = "test"
game = "game"

[[mods]]
id = 1
name = "Example"
direct = true
file_ids = [10]
"#,
    )
    .unwrap();
    let downloads = dir.path().join(".nmc/downloads/1");
    std::fs::create_dir_all(&downloads).unwrap();
    {
        use std::io::Write;
        let file = std::fs::File::create(downloads.join("10-mod.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("Data/foo.esp", options).unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();
    }

    let output = run(
        &["files", "config", "1", "--strip-levels", "0", "--no-pager"],
        dir.path(),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Cleared extraction options for file 10"),
        "{stdout}"
    );
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(!manifest.contains("[files"), "{manifest}");
}

#[test]
fn files_all_folders_accepts_archives_without_folders() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        r#"
[project]
name = "test"
game = "game"

[[mods]]
id = 1
name = "Example"
direct = true
file_ids = [10]
"#,
    )
    .unwrap();
    let downloads = dir.path().join(".nmc/downloads/1");
    std::fs::create_dir_all(&downloads).unwrap();
    {
        use std::io::Write;
        let file = std::fs::File::create(downloads.join("10-mod.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("root.esp", options).unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();
    }

    let output = run(&["files", "--all", "--folders", "--no-pager"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No folders found"), "{stdout}");
}
