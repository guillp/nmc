use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use serde_json::Value;

const MANIFEST: &str = include_str!("fixtures/zbnrcj/nmc.toml");
const LOCK: &str = include_str!("fixtures/zbnrcj/nmc.lock");
const SHARED_PATH: &str = "Data/Shared/load-order.txt";
const MAX_FIXTURE_BYTES: u64 = 50_000_000;
const BENCHMARK_ITERATIONS: usize = 5;

struct TestProject {
    _temp: tempfile::TempDir,
    root: PathBuf,
}

struct Scenario {
    mod_count: usize,
    file_count: usize,
    recorded_bytes: u64,
    synthetic_bytes: u64,
}

impl TestProject {
    fn new() -> (Self, Scenario) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        std::fs::create_dir(&root).unwrap();
        for directory in [
            root.join("home"),
            root.join("home/AppData/Roaming"),
            root.join("home/AppData/Local"),
            root.join("home/Library/Application Support"),
            root.join("home/Library/Caches"),
            root.join("config"),
            root.join("cache"),
        ] {
            std::fs::create_dir_all(directory).unwrap();
        }
        std::fs::write(root.join("nmc.toml"), MANIFEST).unwrap();
        std::fs::write(root.join("nmc.lock"), LOCK).unwrap();
        let scenario = prepare_synthetic_archives(&root);
        (Self { _temp: temp, root }, scenario)
    }

    fn run(&self, args: &[&str]) -> Output {
        let home = self.root.join("home");
        Command::new(env!("CARGO_BIN_EXE_nmc"))
            .args(["--no-progress", "--no-pager"])
            .args(args)
            .current_dir(&self.root)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("APPDATA", home.join("AppData/Roaming"))
            .env("LOCALAPPDATA", home.join("AppData/Local"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("HTTP_PROXY", "http://127.0.0.1:9")
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .env("ALL_PROXY", "http://127.0.0.1:9")
            .env("http_proxy", "http://127.0.0.1:9")
            .env("https_proxy", "http://127.0.0.1:9")
            .env("all_proxy", "http://127.0.0.1:9")
            .env("NO_PROXY", "")
            .env("no_proxy", "")
            .env("NO_COLOR", "1")
            .env_remove("NMC_API_KEY")
            .env_remove("NEXUS_API_KEY")
            .env_remove("NEXUSMODS_COOKIES")
            .output()
            .expect("failed to run nmc")
    }

    fn run_checked(&self, args: &[&str]) -> Output {
        let output = self.run(args);
        assert_success(&output, args);
        output
    }
}

fn assert_success(output: &Output, args: &[&str]) {
    assert!(
        output.status.success(),
        "nmc {args:?}\nstatus: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn prepare_synthetic_archives(root: &Path) -> Scenario {
    let mut lock: Value = serde_json::from_str(LOCK).unwrap();
    assert_eq!(lock["game"], "stardewvalley");
    assert_eq!(lock["collections"][0]["slug"], "zbnrcj");
    assert_eq!(lock["collections"][0]["revision"], 5);

    let mod_ids: Vec<u64> = lock["mods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|locked_mod| locked_mod["id"].as_u64().unwrap())
        .collect();
    assert!(mod_ids.len() >= 3);
    let winner = *mod_ids.last().unwrap();
    let mut file_count = 0;
    let mut recorded_bytes = 0;
    let mut synthetic_bytes = 0;

    for (position, locked_mod) in lock["mods"].as_array_mut().unwrap().iter_mut().enumerate() {
        let mod_id = locked_mod["id"].as_u64().unwrap();
        for file in locked_mod["files"].as_array_mut().unwrap() {
            let archive = file["archive"].as_str().unwrap();
            let path = root.join(archive);
            let size = file["size"].as_u64().unwrap_or(0);
            write_archive(&path, mod_id, position, size);
            let bytes = std::fs::read(&path).unwrap();
            file["blake3"] = Value::String(blake3::hash(&bytes).to_hex().to_string());
            file_count += 1;
            recorded_bytes += size;
            synthetic_bytes += u64::try_from(bytes.len()).unwrap();
        }
    }

    assert!(recorded_bytes > 0 && recorded_bytes <= MAX_FIXTURE_BYTES);
    lock["conflicts"] = serde_json::json!([{
        "path": SHARED_PATH,
        "mods": &mod_ids,
        "winner": winner,
    }]);
    std::fs::write(
        root.join("nmc.lock"),
        serde_json::to_string_pretty(&lock).unwrap(),
    )
    .unwrap();

    Scenario {
        mod_count: mod_ids.len(),
        file_count,
        recorded_bytes,
        synthetic_bytes,
    }
}

fn write_archive(path: &Path, mod_id: u64, position: usize, recorded_size: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let padding = usize::try_from(recorded_size.saturating_sub(1024))
        .unwrap_or(0)
        .min(1024 * 1024);

    writer
        .start_file(format!("Data/Mods/{mod_id}.txt"), options)
        .unwrap();
    writer
        .write_all(format!("mod {mod_id}\n").as_bytes())
        .unwrap();
    writer.write_all(&vec![b'x'; padding]).unwrap();
    writer.start_file(SHARED_PATH, options).unwrap();
    writer
        .write_all(format!("winner {position}\n").as_bytes())
        .unwrap();
    writer.finish().unwrap();
}

fn extracted_text(root: &Path, relative: &str) -> String {
    std::fs::read_to_string(root.join(relative)).unwrap()
}

#[test]
fn locked_collection_workflow_is_offline_and_reproducible() {
    let (project, scenario) = TestProject::new();
    assert!(scenario.file_count >= scenario.mod_count);

    let output = project.run_checked(&["show"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Debug Tools"), "{stdout}");
    assert!(stdout.contains(&scenario.mod_count.to_string()), "{stdout}");

    let output = project.run_checked(&["download"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("already present"), "{stdout}");
    assert!(
        stdout.contains(&scenario.file_count.to_string()),
        "{stdout}"
    );

    let output = project.run_checked(&["files", "--conflicts"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("load-order.txt"), "{stdout}");
    assert!(stdout.contains("winner:"), "{stdout}");

    project.run_checked(&["extract"]);

    let target = project.root.join("mods");
    let unique_files = std::fs::read_dir(target.join("Data/Mods")).unwrap().count();
    assert_eq!(unique_files, scenario.mod_count);
    let shared = extracted_text(&target, SHARED_PATH);
    assert_eq!(shared, format!("winner {}\n", scenario.mod_count - 1));

    let lock: Value =
        serde_json::from_str(&std::fs::read_to_string(project.root.join("nmc.lock")).unwrap())
            .unwrap();
    for locked_mod in lock["mods"].as_array().unwrap() {
        let mod_id = locked_mod["id"].as_u64().unwrap();
        let unique = extracted_text(&target, &format!("Data/Mods/{mod_id}.txt"));
        assert!(unique.starts_with(&format!("mod {mod_id}\n")));
        for file in locked_mod["files"].as_array().unwrap() {
            assert!(file["blake3"].as_str().is_some_and(|hash| hash.len() == 64));
        }
    }
}

#[test]
fn show_auto_download_can_be_disabled_for_offline_and_json() {
    let (project, _) = TestProject::new();
    let lock: Value =
        serde_json::from_str(&std::fs::read_to_string(project.root.join("nmc.lock")).unwrap())
            .unwrap();
    let archive = lock["mods"][0]["files"][0]["archive"]
        .as_str()
        .unwrap()
        .to_owned();
    std::fs::remove_file(project.root.join(archive)).unwrap();

    let output = project.run(&["show"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot download"), "{stderr}");

    let output = project.run_checked(&["show", "--offline"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Debug Tools"), "{stdout}");

    let output = project.run_checked(&["show", "--json"]);
    serde_json::from_slice::<Value>(&output.stdout).unwrap();
}

#[test]
#[ignore = "performance benchmark; run with --ignored --nocapture"]
fn benchmark_locked_collection_workflow() {
    println!(
        "Profile: {}",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    let mut download_times = Vec::new();
    let mut conflict_times = Vec::new();
    let mut extract_times = Vec::new();
    let mut total_times = Vec::new();

    for iteration in 0..BENCHMARK_ITERATIONS {
        let (project, scenario) = TestProject::new();
        if iteration == 0 {
            println!(
                "Collection zbnrcj: {} mods, {} files, {} recorded bytes, {} synthetic bytes",
                scenario.mod_count,
                scenario.file_count,
                scenario.recorded_bytes,
                scenario.synthetic_bytes
            );
        }

        let total_start = Instant::now();
        let start = Instant::now();
        project.run_checked(&["download"]);
        download_times.push(start.elapsed());

        let start = Instant::now();
        project.run_checked(&["files", "--conflicts"]);
        conflict_times.push(start.elapsed());

        let start = Instant::now();
        project.run_checked(&["extract"]);
        extract_times.push(start.elapsed());
        total_times.push(total_start.elapsed());

        println!(
            "iteration {}: {:.3} ms",
            iteration + 1,
            millis(total_times.last().unwrap())
        );
    }

    print_summary("download (cached archives)", &download_times);
    print_summary("files --conflicts", &conflict_times);
    print_summary("extract", &extract_times);
    print_summary("total", &total_times);
}

fn millis(duration: &Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn print_summary(label: &str, values: &[Duration]) {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    println!(
        "{label}: min {:.3} ms, median {:.3} ms, max {:.3} ms",
        millis(sorted.first().unwrap()),
        millis(&median),
        millis(sorted.last().unwrap())
    );
}
