//! Listing and extracting mod archives.
//!
//! Every format `.unarc-rs` knows is handled natively in pure Rust — `.zip`,
//! `.7z`, `.rar` and many legacy formats — so no external tool is required.
//!
//! All entry paths are normalised and validated before use so that a malicious
//! archive cannot escape the destination directory via `..` or absolute paths.

use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result};
use unarc_rs::unified::{ArchiveFormat, ArchiveOptions, UnifiedArchive};

use crate::error::Error;
use crate::manifest::FileOptions;

/// Cap on the decompressed size of a single archive entry (16 GiB). This leaves
/// generous headroom for large uncompressed mod assets while still bounding
/// decompression-bomb allocations.
const MAX_ENTRY_SIZE: u64 = 16 * 1024 * 1024 * 1024;

/// Detect the archive format from the file's content (magic bytes), falling
/// back to its extension. `None` means the file is not a readable archive.
pub fn detect(path: &Path) -> Option<ArchiveFormat> {
    let mut file = File::open(path).ok()?;
    ArchiveFormat::detect(&mut file, Some(path)).ok().flatten()
}

/// Normalise an archive entry name to a forward-slash relative path.
///
/// Returns `None` for entries that are empty or attempt path traversal.
pub fn normalize(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => continue,
            ".." => return None,
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

/// The destination-relative path for an archive entry, or `None` to skip it.
///
/// `strip_levels` drops leading components (to unwrap a top-level folder),
/// `ignore` globs are matched against the resulting path, and `add_level`
/// prepends a folder to what is left.
fn target_path(name: &str, options: &FileOptions) -> Option<String> {
    let normalized = normalize(name)?;
    let stripped = strip_components(&normalized, options.strip_levels)?;
    if options
        .ignore
        .iter()
        .any(|pattern| glob_match(pattern, &stripped))
    {
        return None;
    }
    // `normalize` also rejects an `add_level` that would escape the destination.
    match options.add_level.as_deref().and_then(normalize) {
        Some(level) => Some(format!("{level}/{stripped}")),
        None => Some(stripped),
    }
}

/// Drop the first `levels` path components, or `None` when nothing is left.
pub fn strip_components(path: &str, levels: u32) -> Option<String> {
    let mut parts = path.split('/');
    for _ in 0..levels {
        parts.next()?;
    }
    let rest: Vec<&str> = parts.collect();
    if rest.is_empty() {
        None
    } else {
        Some(rest.join("/"))
    }
}

/// Match `text` against a glob `pattern`. `*` matches any run of characters
/// (including `/`) and `?` matches a single character.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            mark = t;
            p += 1;
        } else if let Some(s) = star {
            p = s + 1;
            mark += 1;
            t = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

/// List the file paths an archive will produce (directories excluded), after
/// applying `options`.
pub fn list(path: &Path, options: &FileOptions) -> Result<Vec<String>> {
    let mut archive = open(path)?;
    let entries = archive
        .entries()
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut listed = Vec::new();
    for entry in &entries {
        if entry.is_directory() {
            continue;
        }
        if let Some(name) = target_path(entry.name(), options) {
            listed.push(name);
        }
    }
    Ok(listed)
}

/// Extract every entry of an archive into `dest`, applying `options`.
pub fn extract(path: &Path, dest: &Path, options: &FileOptions) -> Result<()> {
    crate::vlog!("extracting {} into {}", path.display(), dest.display());
    std::fs::create_dir_all(dest)
        .with_context(|| format!("failed to create {}", dest.display()))?;

    let mut archive = open(path)?;
    while let Some(entry) = archive
        .next_entry()
        .with_context(|| format!("failed to read {}", path.display()))?
    {
        let Some(name) = target_path(entry.name(), options) else {
            archive.skip(&entry)?;
            continue;
        };
        let out = dest.join(&name);
        if entry.is_directory() {
            std::fs::create_dir_all(&out)?;
            archive.skip(&entry)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file =
            File::create(&out).with_context(|| format!("failed to create {}", out.display()))?;
        archive.read_to(&entry, &mut file).with_context(|| {
            format!("failed to extract {} from {}", entry.name(), path.display())
        })?;
    }
    Ok(())
}

/// Open an archive, detecting its format from the content and, failing that,
/// the file extension.
fn open(path: &Path) -> Result<UnifiedArchive<File>> {
    let mut file =
        File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let format = ArchiveFormat::detect(&mut file, Some(path))
        .with_context(|| format!("failed to read {}", path.display()))?
        .ok_or_else(|| Error::UnsupportedArchive(path.display().to_string()))?;
    let options = ArchiveOptions::new().with_max_entry_size(Some(MAX_ENTRY_SIZE));
    format
        .open_with_options(file, options)
        .with_context(|| format!("failed to open archive {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_and_rejects() {
        assert_eq!(normalize("./a/b.txt").as_deref(), Some("a/b.txt"));
        assert_eq!(normalize("a\\b\\c.txt").as_deref(), Some("a/b/c.txt"));
        assert_eq!(normalize("/abs/path.txt").as_deref(), Some("abs/path.txt"));
        assert_eq!(normalize("a/../b.txt"), None);
        assert_eq!(normalize(".."), None);
        assert_eq!(normalize(""), None);
    }

    fn create_zip(path: &Path, files: &[(&str, &[u8])]) {
        use std::io::Write;

        let file = File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = Default::default();
        for (name, data) in files {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn detects_archives_by_content_or_extension() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("test.zip");
        create_zip(&zip_path, &[("a.txt", b"hi")]);

        // Extension present.
        assert!(detect(&zip_path).is_some());

        // Same bytes with no extension: detected from the magic bytes.
        let no_ext = dir.path().join("0f722df3");
        std::fs::copy(&zip_path, &no_ext).unwrap();
        assert!(detect(&no_ext).is_some());
        assert_eq!(
            list(&no_ext, &FileOptions::default()).unwrap(),
            vec!["a.txt"]
        );

        // A plain file is not an archive.
        let notes = dir.path().join("notes.txt");
        std::fs::write(&notes, b"not an archive").unwrap();
        assert!(detect(&notes).is_none());
    }

    #[test]
    fn glob_matches() {
        assert!(glob_match("path/*", "path/a/b"));
        assert!(glob_match("*.txt", "a/b.txt"));
        assert!(glob_match("Data/?.esp", "Data/a.esp"));
        assert!(glob_match("*", "anything"));
        assert!(!glob_match("Data/*.esp", "Other/a.esp"));
        assert!(!glob_match("Data/*.esp", "Data/a.txt"));
    }

    #[test]
    fn applies_strip_levels_and_ignore() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("test.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions = Default::default();
            for name in [
                "Wrapper/Data/keep.esp",
                "Wrapper/Data/skip.txt",
                "Wrapper/docs/readme.md",
            ] {
                writer.start_file(name, options).unwrap();
                writer.write_all(b"x").unwrap();
            }
            writer.finish().unwrap();
        }

        let options = FileOptions {
            strip_levels: 1,
            add_level: None,
            ignore: vec!["docs/*".into(), "*.txt".into()],
        };
        let mut listed = list(&zip_path, &options).unwrap();
        listed.sort();
        assert_eq!(listed, vec!["Data/keep.esp"]);

        let out = dir.path().join("out");
        extract(&zip_path, &out, &options).unwrap();
        assert!(out.join("Data/keep.esp").is_file());
        assert!(!out.join("Data/skip.txt").exists());
        assert!(!out.join("docs").exists());
    }

    #[test]
    fn applies_add_level() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("test.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions = Default::default();
            for name in ["Wrapper/Data/a.esp", "Wrapper/readme.md"] {
                writer.start_file(name, options).unwrap();
                writer.write_all(b"x").unwrap();
            }
            writer.finish().unwrap();
        }

        // strip the wrapper, then add a level back on top.
        let options = FileOptions {
            strip_levels: 1,
            add_level: Some("MyMod".into()),
            ignore: vec![],
        };
        let mut listed = list(&zip_path, &options).unwrap();
        listed.sort();
        assert_eq!(listed, vec!["MyMod/Data/a.esp", "MyMod/readme.md"]);

        let out = dir.path().join("out");
        extract(&zip_path, &out, &options).unwrap();
        assert!(out.join("MyMod/Data/a.esp").is_file());
        assert!(out.join("MyMod/readme.md").is_file());
    }

    #[test]
    fn add_level_cannot_escape_the_destination() {
        // A hand-edited `..` in add_level is ignored rather than escaping.
        let options = FileOptions {
            add_level: Some("../evil".into()),
            ..FileOptions::default()
        };
        assert_eq!(target_path("a.txt", &options).as_deref(), Some("a.txt"));
    }

    #[test]
    fn lists_and_extracts_zip() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("test.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions = Default::default();
            writer.start_file("Data/foo.esp", options).unwrap();
            writer.write_all(b"hello").unwrap();
            writer.start_file("Data/sub/bar.txt", options).unwrap();
            writer.write_all(b"world").unwrap();
            writer.finish().unwrap();
        }

        let options = FileOptions::default();
        let mut listed = list(&zip_path, &options).unwrap();
        listed.sort();
        assert_eq!(listed, vec!["Data/foo.esp", "Data/sub/bar.txt"]);

        let out = dir.path().join("out");
        extract(&zip_path, &out, &options).unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join("Data/foo.esp")).unwrap(),
            "hello"
        );
        assert_eq!(
            std::fs::read_to_string(out.join("Data/sub/bar.txt")).unwrap(),
            "world"
        );
    }
}
