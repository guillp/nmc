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
        let options: zip::write::SimpleFileOptions = Default::default();
        writer.start_file("Data/foo.esp", options).unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();
    }

    let output = run(&["files", "--all", "--no-pager"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Data/foo.esp"), "{stdout}");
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

    let output = run(&["reset"], dir.path());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = std::fs::read_to_string(dir.path().join("nmc.toml")).unwrap();
    assert!(!manifest.contains("Example"), "{manifest}");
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

    let output = run(&["files", "1", "--clear", "--ignore", "docs/*"], dir.path());
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--clear") && stderr.contains("--ignore"),
        "{stderr}"
    );
}

#[test]
fn file_flag_requires_a_configuration_directive() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nmc.toml"),
        "[project]\nname = \"test\"\ngame = \"game\"\n",
    )
    .unwrap();

    let output = run(&["files", "1", "--file", "10"], dir.path());

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--file requires"), "{stderr}");
}
