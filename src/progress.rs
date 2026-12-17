//! Download progress reporting.
//!
//! `download` runs in two phases: first every mod is resolved against the API
//! (a [`Collecting`] spinner), then the archives are fetched. Downloads are
//! sequential, so a batch shows two bars: one for the whole batch (bytes, or a
//! spinner when the total size is unknown) and one for the file currently being
//! written. Both show the transfer speed. Disable with `--no-progress`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use indicatif::{MultiProgress, ProgressBar, ProgressStyle};

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Progress templates. Kept as consts so a test can assert they parse.
const OVERALL_TEMPLATE: &str =
    "[{bar:35}] {bytes}/{total_bytes} ({bytes_per_sec}, {eta}) · {msg} {spinner}";
const OVERALL_SPINNER_TEMPLATE: &str = "Downloading {bytes} ({bytes_per_sec}) · {msg}";
const FILE_TEMPLATE: &str = "[{bar:35}] {bytes}/{total_bytes} ({bytes_per_sec}, {eta}) · {msg}";

/// Enable or disable progress bars globally.
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

/// Whether progress bars are enabled.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// A two-level progress view for a batch of file downloads.
pub struct Downloads {
    multi: MultiProgress,
    overall: ProgressBar,
    files_total: u64,
    files_done: AtomicU64,
    active: bool,
}

impl Downloads {
    /// `total_bytes` may be 0 when the sizes are not all known.
    pub fn new(files_total: u64, total_bytes: u64) -> Self {
        let multi = MultiProgress::new();
        if !enabled() || files_total == 0 {
            return Self {
                multi,
                overall: ProgressBar::hidden(),
                files_total,
                files_done: AtomicU64::new(0),
                active: false,
            };
        }

        let overall = if total_bytes > 0 {
            let bar = multi.add(ProgressBar::new(total_bytes));
            bar.set_style(
                ProgressStyle::with_template(OVERALL_TEMPLATE)
                    .unwrap_or_else(|_| ProgressStyle::default_bar()),
            );
            // Keep the trailing spinner animating even while a chunk is in
            // flight, so a slow transfer still looks alive.
            bar.enable_steady_tick(Duration::from_millis(120));
            bar
        } else {
            let bar = multi.add(ProgressBar::new_spinner());
            bar.set_style(
                ProgressStyle::with_template(OVERALL_SPINNER_TEMPLATE)
                    .unwrap_or_else(|_| ProgressStyle::default_spinner()),
            );
            bar.enable_steady_tick(Duration::from_millis(120));
            bar
        };
        overall.set_message(files_label(0, files_total));

        Self {
            multi,
            overall,
            files_total,
            files_done: AtomicU64::new(0),
            active: true,
        }
    }

    /// Begin a file, showing its name and (when known) its size. Each call gets
    /// its own bar, so several files can be downloaded concurrently.
    pub fn start_file(&self, label: &str, size: Option<u64>) -> FileProgress<'_> {
        if !self.active {
            return FileProgress {
                bar: ProgressBar::hidden(),
                downloads: self,
            };
        }
        let bar = self.multi.add(ProgressBar::new(size.unwrap_or(0)));
        bar.set_style(
            ProgressStyle::with_template(FILE_TEMPLATE)
                .unwrap_or_else(|_| ProgressStyle::default_bar()),
        );
        bar.set_message(truncate(label));
        FileProgress {
            bar,
            downloads: self,
        }
    }

    fn bump_files_done(&self) {
        let done = self.files_done.fetch_add(1, Ordering::Relaxed) + 1;
        self.overall
            .set_message(files_label(done, self.files_total));
    }

    /// Clear the progress view.
    pub fn finish(&self) {
        self.overall.finish_and_clear();
        let _ = self.multi.clear();
    }
}

/// Progress for one file in a [`Downloads`] batch.
pub struct FileProgress<'a> {
    bar: ProgressBar,
    downloads: &'a Downloads,
}

impl FileProgress<'_> {
    /// Report bytes written for this file.
    pub fn advance(&self, bytes: u64) {
        self.bar.inc(bytes);
        self.downloads.overall.inc(bytes);
    }

    /// Finish this file.
    pub fn finish(self) {
        self.bar.set_position(self.bar.length().unwrap_or(0));
        self.bar.finish_and_clear();
        self.downloads.bump_files_done();
    }
}

/// A single-line progress view for a phase that walks a list of items
/// (resolving mods, checking collections, ...). It names the item currently
/// being handled, which is useful when a large collection takes a while.
pub struct Collecting {
    bar: ProgressBar,
    total: u64,
    started: AtomicU64,
}

impl Collecting {
    /// `label` is the leading text (e.g. `Resolving mods`); `total` the count.
    pub fn new(label: &str, total: u64) -> Self {
        let bar = if !enabled() || total == 0 {
            ProgressBar::hidden()
        } else {
            let bar = ProgressBar::new_spinner();
            bar.set_style(
                ProgressStyle::with_template(&collecting_template(label))
                    .unwrap_or_else(|_| ProgressStyle::default_spinner()),
            );
            bar.enable_steady_tick(Duration::from_millis(120));
            bar
        };
        bar.set_message(format!("0/{total}"));
        Self {
            bar,
            total,
            started: AtomicU64::new(0),
        }
    }

    /// Note that `current` is about to be handled.
    pub fn tick(&self, current: &str) {
        let started = self.started.fetch_add(1, Ordering::Relaxed) + 1;
        self.bar
            .set_message(resolving_label(started, self.total, current));
    }

    /// Clear the progress view.
    pub fn finish(&self) {
        self.bar.finish_and_clear();
    }
}

/// A single-line, byte-based progress view for a phase that streams whole files
/// (hashing archives).
///
/// Unlike [`Collecting`], which counts items and so can look finished while one
/// large item is still running, this tracks the bytes processed: a single
/// multi-gigabyte archive keeps the bar moving.
pub struct Hashing {
    bar: ProgressBar,
}

impl Hashing {
    /// `label` is the leading text (e.g. `Hashing archives`); `total` the total
    /// number of bytes to process.
    pub fn new(label: &str, total: u64) -> Self {
        let bar = if !enabled() || total == 0 {
            ProgressBar::hidden()
        } else {
            let bar = ProgressBar::new(total);
            bar.set_style(
                ProgressStyle::with_template(&hashing_template(label))
                    .unwrap_or_else(|_| ProgressStyle::default_bar()),
            );
            bar.enable_steady_tick(Duration::from_millis(120));
            bar
        };
        Self { bar }
    }

    /// Name the file currently being hashed.
    pub fn set_current(&self, label: &str) {
        self.bar.set_message(truncate(label));
    }

    /// Report bytes processed.
    pub fn advance(&self, bytes: u64) {
        self.bar.inc(bytes);
    }

    /// Clear the progress view.
    pub fn finish(&self) {
        self.bar.finish_and_clear();
    }
}

fn collecting_template(label: &str) -> String {
    format!("{label} {{spinner}} {{msg}}")
}

fn hashing_template(label: &str) -> String {
    format!("{label} [{{bar:35}}] {{bytes}}/{{total_bytes}} ({{bytes_per_sec}}, {{eta}}) · {{msg}}")
}

fn files_label(done: u64, total: u64) -> String {
    format!("{done}/{total} files")
}

fn resolving_label(started: u64, total: u64, current: &str) -> String {
    format!("{started}/{total} · {}", truncate(current))
}

fn truncate(label: &str) -> String {
    const MAX: usize = 72;
    let label = crate::util::sanitize(label);
    if label.chars().count() <= MAX {
        label
    } else {
        let head: String = label.chars().take(MAX - 1).collect();
        format!("{head}…")
    }
}

/// Label for a hashing progress tick: the mod, the archive being hashed and its
/// size, so a long hashing phase names what it is currently working on.
pub fn hashing_label(mod_name: &str, file_name: &str, size: Option<u64>) -> String {
    let size = size
        .map(crate::util::human_size)
        .unwrap_or_else(|| "unknown size".to_string());
    format!("{mod_name} · {file_name} · {size}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_labels_are_unchanged() {
        assert_eq!(truncate("mod-1.zip"), "mod-1.zip");
    }

    #[test]
    fn long_labels_are_truncated() {
        let long = "a".repeat(100);
        let out = truncate(&long);
        assert_eq!(out.chars().count(), 72);
        assert!(out.ends_with('…'));
    }

    #[test]
    fn hashing_label_names_the_mod_file_and_size() {
        assert_eq!(
            hashing_label("My Mod", "mod.zip", Some(1024)),
            "My Mod · mod.zip · 1.0 KiB"
        );
        assert_eq!(
            hashing_label("My Mod", "mod.zip", None),
            "My Mod · mod.zip · unknown size"
        );
    }

    #[test]
    fn files_label_formats_counts() {
        assert_eq!(files_label(3, 10), "3/10 files");
    }

    #[test]
    fn resolving_label_formats_counts() {
        assert_eq!(resolving_label(2, 5, "a mod"), "2/5 · a mod");
    }

    #[test]
    fn collecting_template_is_valid() {
        assert!(ProgressStyle::with_template(&collecting_template("Resolving mods")).is_ok());
    }

    #[test]
    fn hashing_template_is_valid() {
        assert!(ProgressStyle::with_template(&hashing_template("Hashing archives")).is_ok());
    }

    #[test]
    fn progress_templates_are_valid() {
        for template in [OVERALL_TEMPLATE, OVERALL_SPINNER_TEMPLATE, FILE_TEMPLATE] {
            assert!(
                ProgressStyle::with_template(template).is_ok(),
                "invalid progress template: {template}"
            );
        }
    }

    #[test]
    fn tracks_overall_and_file_progress() {
        let downloads = Downloads::new(2, 100);
        let file = downloads.start_file("a.zip", Some(60));
        file.advance(60);
        file.finish();
        assert_eq!(downloads.overall.position(), 60);
        downloads.finish();
    }
}
