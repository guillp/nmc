//! Small shared helpers: hashing, prompting, formatting, atomic writes.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use rayon::prelude::*;

/// Compute the BLAKE3 checksum of a file.
pub fn hash_file(path: &Path) -> Result<String> {
    hash_file_with(path, |_| {})
}

/// Like [`hash_file`], but calls `on_bytes` with the size of each block as it is
/// hashed, so a caller can show progress while a large file is processed.
///
/// The file is read into a reusable buffer and hashed in large blocks with
/// BLAKE3's parallel implementation. Buffered I/O avoids the undefined behavior
/// that file-backed maps can exhibit if another process modifies the file.
pub fn hash_file_with(path: &Path, mut on_bytes: impl FnMut(u64)) -> Result<String> {
    // Large enough for BLAKE3 to parallelise a block, small enough to keep the
    // progress bar moving.
    const BLOCK: usize = 16 * 1024 * 1024;

    let mut file = std::fs::File::open(path)
        .with_context(|| format!("failed to open {} for hashing", path.display()))?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; BLOCK];
    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("failed to read {} for hashing", path.display()));
            }
        };
        hasher.update_rayon(&buffer[..read]);
        on_bytes(read as u64);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Run `f` over `items` with a small bounded thread pool, preserving order.
///
/// Used for API resolution and downloads: enough concurrency to hide network
/// latency without hammering NexusMods' rate limits.
pub fn parallel_map<T, R, F>(items: &[T], f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync + Send,
{
    let threads = items.len().clamp(1, 4);
    match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
        Ok(pool) => pool.install(|| items.par_iter().map(f).collect()),
        Err(_) => items.iter().map(f).collect(),
    }
}

/// How many threads to hash with: half the available cores (at least one), so a
/// long run leaves the machine responsive.
pub fn worker_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| (n.get() / 2).max(1))
        .unwrap_or(1)
}

/// Seconds since the Unix epoch (0 if the clock is before the epoch).
pub fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Format a count with a properly pluralized noun: `1 mod`, `2 mods`.
pub fn pluralize(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

/// Render a byte count in a human-friendly unit.
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

/// Compare two strings in a human-friendly "natural" order: runs of digits are
/// compared by value, so `file2` sorts before `file10`. Comparison is
/// case-insensitive, with a case-sensitive tie-break so the order stays total.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    let mut ai = a.char_indices().peekable();
    let mut bi = b.char_indices().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some((ia, ca)), Some((ib, cb))) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let na = take_digits(a, ia, &mut ai);
                    let nb = take_digits(b, ib, &mut bi);
                    match compare_numeric(na, nb) {
                        Ordering::Equal => continue,
                        other => return other,
                    }
                } else {
                    ai.next();
                    bi.next();
                    match ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase()) {
                        Ordering::Equal => continue,
                        other => return other,
                    }
                }
            }
        }
    }
}

/// Consume and return the leading run of ASCII digits as a slice of `text`.
fn take_digits<'a>(
    text: &'a str,
    start: usize,
    iter: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
) -> &'a str {
    let mut end = start;
    while let Some(&(index, c)) = iter.peek() {
        if c.is_ascii_digit() {
            end = index + c.len_utf8();
            iter.next();
        } else {
            break;
        }
    }
    &text[start..end]
}

/// Compare two digit strings by numeric value, then by original length so a
/// shorter spelling (`1`) sorts before a zero-padded one (`01`).
fn compare_numeric(a: &str, b: &str) -> std::cmp::Ordering {
    let ta = a.trim_start_matches('0');
    let tb = b.trim_start_matches('0');
    ta.len()
        .cmp(&tb.len())
        .then_with(|| ta.cmp(tb))
        .then_with(|| a.len().cmp(&b.len()))
}

/// Ask the user a question on stdout and read a single line from stdin.
pub fn prompt(question: &str) -> Result<String> {
    print!("{question}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

/// Write `contents` to `path` atomically (write to a sibling temp file, then rename).
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    atomic_write_with_mode(path, contents, None)
}

/// Like [`atomic_write`], but creates the file readable only by its owner on
/// Unix. Use this for files that hold credentials.
pub fn atomic_write_private(path: &Path, contents: &[u8]) -> Result<()> {
    atomic_write_with_mode(path, contents, Some(0o600))
}

fn atomic_write_with_mode(path: &Path, contents: &[u8], mode: Option<u32>) -> Result<()> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "nmc".to_string());
    let mut last_error = None;
    for _ in 0..128 {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".{name}.{}.{unique}.nmc-tmp", std::process::id()));
        match write_file(&tmp, contents, mode) {
            Ok(()) => {
                if let Err(error) = std::fs::rename(&tmp, path) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(error)
                        .with_context(|| format!("failed to replace {}", path.display()));
                }
                return Ok(());
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(error).with_context(|| format!("failed to write {}", tmp.display()));
            }
        }
    }
    Err(last_error
        .map(anyhow::Error::from)
        .unwrap_or_else(|| anyhow::anyhow!("could not allocate a temporary file")))
    .with_context(|| format!("failed to write {}", path.display()))
}

fn write_file(path: &Path, contents: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        if let Some(mode) = mode {
            options.mode(mode);
        }
        let mut file = options.open(path)?;
        file.write_all(contents)?;
        file.sync_all()?;
        if let Some(mode) = mode {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = options.open(path)?;
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    }
}

/// Validate a NexusMods game domain (e.g. `baldursgate3`).
pub fn validate_game_domain(game: &str) -> Result<()> {
    if game.is_empty()
        || !game
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        bail!("invalid NexusMods game domain `{game}`");
    }
    Ok(())
}

/// Validate a portable, single archive filename.
pub fn validate_file_name(name: &str) -> Result<()> {
    let mut components = Path::new(name).components();
    let single_normal_component =
        matches!(components.next(), Some(std::path::Component::Normal(_)))
            && components.next().is_none();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':'])
        || !single_normal_component
    {
        bail!("unsafe archive filename `{name}`");
    }
    Ok(())
}

/// Validate a portable relative path using forward slashes.
pub fn validate_relative_path(path: &str) -> Result<std::path::PathBuf> {
    if path.is_empty() || path.starts_with(['/', '\\']) || path.contains(['\\', ':']) {
        bail!("unsafe relative path `{path}`");
    }
    let parsed = Path::new(path);
    let mut components = parsed.components();
    if !components.all(|component| matches!(component, std::path::Component::Normal(_))) {
        bail!("unsafe relative path `{path}`");
    }
    Ok(parsed.to_path_buf())
}

/// Resolve an existing path and verify that it remains beneath `root`.
pub fn canonicalize_inside(path: &Path, root: &Path) -> Result<std::path::PathBuf> {
    let root = std::fs::canonicalize(root)
        .with_context(|| format!("failed to resolve {}", root.display()))?;
    let path = std::fs::canonicalize(path)
        .with_context(|| format!("failed to resolve {}", path.display()))?;
    if !path.starts_with(&root) {
        bail!("path {} escapes {}", path.display(), root.display());
    }
    Ok(path)
}

/// Resolve `path` against `base` unless it is already absolute.
///
/// A leading `~` (alone or followed by `/`) is expanded to the user's home
/// directory first, so `~/Games/Mods` works as expected.
pub fn resolve_path(base: &Path, path: &str) -> std::path::PathBuf {
    if let Some(expanded) = expand_home(path) {
        return expanded;
    }
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

/// Expand a leading `~`/`~/` to the home directory. Returns `None` for any
/// other path (including `~user`), which is then resolved normally.
fn expand_home(path: &str) -> Option<std::path::PathBuf> {
    if path == "~" {
        return dirs::home_dir();
    }
    let rest = path
        .strip_prefix("~/")
        .or_else(|| path.strip_prefix("~\\"))?;
    Some(dirs::home_dir()?.join(rest))
}

pub fn display_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Mask an API key for display, keeping only a short prefix/suffix.
pub fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 8 {
        return "*".repeat(chars.len());
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

static LINKS: AtomicBool = AtomicBool::new(true);

/// Enable or disable OSC 8 hyperlinks globally (``--no-links``).
pub fn set_links_enabled(enabled: bool) {
    LINKS.store(enabled, Ordering::Relaxed);
}

/// Whether hyperlinks should be emitted: not disabled by the user, stdout is a
/// terminal, and `TERM` is not `dumb`.
fn links_enabled() -> bool {
    use std::io::IsTerminal;
    if !LINKS.load(Ordering::Relaxed) || !std::io::stdout().is_terminal() {
        return false;
    }
    std::env::var_os("TERM").is_none_or(|term| term.to_str() != Some("dumb"))
}

/// Remove control characters from untrusted text (mod names, archive paths)
/// so it cannot inject terminal escape sequences or break line-oriented output.
pub fn sanitize(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// Wrap `text` in an OSC 8 hyperlink pointing at `url`.
///
/// When links are disabled, or the output is not an interactive terminal, the
/// plain `text` is returned so the output stays clean for pipes and logs.
pub fn hyperlink(text: &str, url: &str) -> String {
    let text = sanitize(text);
    if links_enabled() {
        osc8(&text, &sanitize(url))
    } else {
        text
    }
}

/// The raw OSC 8 escape sequence (kept separate so it can be unit-tested).
fn osc8(text: &str, url: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
}

/// Whether ANSI styling should be emitted: stdout is a terminal, `TERM` is not
/// `dumb`, and `NO_COLOR` is unset.
fn color_enabled() -> bool {
    use std::io::IsTerminal;
    if !std::io::stdout().is_terminal() || std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    std::env::var_os("TERM").is_none_or(|term| term.to_str() != Some("dumb"))
}

pub fn print_success(message: &str) {
    if color_enabled() {
        println!("✓ {message}");
    } else {
        println!("{message}");
    }
}

pub fn print_warning(message: &str) {
    if color_enabled() {
        eprintln!("⚠ {message}");
    } else {
        eprintln!("warning: {message}");
    }
}

pub fn print_error(message: &str) {
    if color_enabled() {
        eprintln!("✗ {message}");
    } else {
        eprintln!("error: {message}");
    }
}

pub fn arrow() -> &'static str {
    if color_enabled() { "→" } else { "->" }
}

/// Render a `/`-separated path with its folder separators in bold blue.
///
/// When styling is disabled (not a terminal, `NO_COLOR`, `TERM=dumb`) the plain
/// path is returned so the output stays clean for pipes and logs.
pub fn style_path_separators(path: &str) -> String {
    let path = sanitize(path);
    if color_enabled() {
        styled_separators(&path)
    } else {
        path
    }
}

/// The raw styled form (kept separate so it can be unit-tested).
fn styled_separators(path: &str) -> String {
    path.replace('/', "\x1b[1;34m/\x1b[0m")
}

static PAGER: AtomicBool = AtomicBool::new(true);

/// Enable or disable paging long output (``--no-pager``).
pub fn set_pager_enabled(enabled: bool) {
    PAGER.store(enabled, Ordering::Relaxed);
}

/// Write `text` to stdout, through a pager when one is available and stdout is
/// a terminal. Falls back to printing directly.
pub fn page(text: &str) -> Result<()> {
    use std::io::IsTerminal;

    if !PAGER.load(Ordering::Relaxed) || !std::io::stdout().is_terminal() {
        return print_direct(text);
    }

    let configured = std::env::var("PAGER")
        .ok()
        .filter(|pager| !pager.trim().is_empty());
    let (pager, required) = configured
        .map(|pager| (pager, true))
        .unwrap_or_else(|| ("less -R -F -X".to_string(), false));

    match spawn_pager(&pager) {
        Ok(mut child) => {
            let stdin = child.stdin.take().context("pager stdin is unavailable")?;
            finish_pager(child, stdin, text)
        }
        Err(error) if required => Err(error).context("failed to start the configured pager"),
        Err(_) => print_direct(text),
    }
}

fn finish_pager(
    mut child: std::process::Child,
    mut stdin: std::process::ChildStdin,
    text: &str,
) -> Result<()> {
    let write_result = stdin.write_all(text.as_bytes());
    drop(stdin);
    let wait_result = child.wait();

    if let Err(error) = write_result
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        return Err(error).context("failed to write output to the pager");
    }
    let status = wait_result.context("failed to wait for the pager")?;
    if !status.success() {
        bail!("pager exited with status {status}");
    }
    Ok(())
}

fn print_direct(text: &str) -> Result<()> {
    use std::io::Write;
    let mut stdout = std::io::stdout();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()?;
    Ok(())
}

/// Start the configured pager.
fn spawn_pager(pager: &str) -> Result<std::process::Child> {
    let args = split_command(pager);
    let program = args.first().context("pager command is empty")?;
    std::process::Command::new(program)
        .args(&args[1..])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to spawn pager `{program}`"))
}

/// Split a command line into arguments, honouring single and double quotes
/// and backslash escapes (enough for `$PAGER` values like `less -R -F -X`).
fn split_command(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(c);
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    in_arg = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        in_arg = true;
                    }
                }
                c if c.is_whitespace() => {
                    if in_arg {
                        args.push(std::mem::take(&mut current));
                        in_arg = false;
                    }
                }
                c => {
                    current.push(c);
                    in_arg = true;
                }
            },
        }
    }
    if in_arg {
        args.push(current);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_size_units() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1024), "1.0 KiB");
        assert_eq!(human_size(1024 * 1024), "1.0 MiB");
    }

    #[test]
    fn pluralize_formats_counts() {
        assert_eq!(pluralize(0, "mod", "mods"), "0 mods");
        assert_eq!(pluralize(1, "mod", "mods"), "1 mod");
        assert_eq!(pluralize(2, "mod", "mods"), "2 mods");
        assert_eq!(pluralize(1, "file", "files"), "1 file");
        assert_eq!(pluralize(5, "collection", "collections"), "5 collections");
    }

    #[test]
    fn hash_file_matches_blake3() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob");
        // Cross the 16 MiB internal block boundary and leave a short tail.
        let data = vec![7u8; 16 * 1024 * 1024 + 123];
        std::fs::write(&path, &data).unwrap();

        let expected = blake3::hash(&data).to_hex().to_string();
        assert_eq!(hash_file(&path).unwrap(), expected);

        // Progress is reported for every byte, and the digest is unchanged.
        let mut seen = 0u64;
        let hashed = hash_file_with(&path, |bytes| seen += bytes).unwrap();
        assert_eq!(hashed, expected);
        assert_eq!(seen, data.len() as u64);

        // An empty file hashes to the empty-input digest.
        let empty = dir.path().join("empty");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(
            hash_file(&empty).unwrap(),
            blake3::hash(b"").to_hex().to_string()
        );
    }

    #[test]
    fn worker_count_is_half_the_cores() {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        assert_eq!(worker_count(), (cores / 2).max(1));
    }

    #[test]
    fn natural_order_sorts_numbers_by_value() {
        let mut names = vec![
            "Data/file10.txt",
            "Data/file2.txt",
            "Data/file1.txt",
            "Data/File20",
            "Data/file3",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec![
                "Data/file1.txt",
                "Data/file2.txt",
                "Data/file3",
                "Data/file10.txt",
                "Data/File20",
            ]
        );
        assert_eq!(natural_cmp("a", "a"), std::cmp::Ordering::Equal);
        assert_eq!(natural_cmp("a", "A"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn mask_short_secret() {
        assert_eq!(mask_secret("abc"), "***");
        assert_eq!(mask_secret("abcdefghij"), "abcd…ghij");
    }

    #[test]
    fn display_paths_are_relative_inside_the_project_only() {
        let root = Path::new("/tmp/project");
        assert_eq!(display_path(root, &root.join("nmc.lock")), "nmc.lock");
        assert_eq!(
            display_path(root, &root.join(".nmc/downloads")),
            ".nmc/downloads"
        );
        assert_eq!(
            display_path(root, Path::new("/tmp/other/mods")),
            "/tmp/other/mods"
        );
    }

    #[test]
    fn expands_a_leading_tilde() {
        let home = dirs::home_dir().expect("a home directory");
        assert_eq!(resolve_path(Path::new("/base"), "~"), home);
        assert_eq!(
            resolve_path(Path::new("/base"), "~/mods"),
            home.join("mods")
        );
    }

    #[test]
    fn leaves_other_paths_alone() {
        assert_eq!(
            resolve_path(Path::new("/base"), "mods"),
            std::path::PathBuf::from("/base/mods")
        );
        assert_eq!(
            resolve_path(Path::new("/base"), "/abs"),
            std::path::PathBuf::from("/abs")
        );
        // `~user` is not expanded.
        assert_eq!(
            resolve_path(Path::new("/base"), "~user/x"),
            std::path::PathBuf::from("/base/~user/x")
        );
    }

    #[test]
    fn split_command_honours_quotes() {
        assert_eq!(
            split_command("less -R -F -X"),
            vec!["less", "-R", "-F", "-X"]
        );
        assert_eq!(
            split_command("\"/path with spaces/pager\" --opt 'a b'"),
            vec!["/path with spaces/pager", "--opt", "a b"]
        );
    }

    #[test]
    fn sanitize_strips_control_characters() {
        assert_eq!(sanitize("a\x1b[31mb\nc\td"), "a[31mbcd");
    }

    #[test]
    fn osc8_embeds_the_url() {
        assert_eq!(
            osc8("name", "https://example.com/x"),
            "\x1b]8;;https://example.com/x\x1b\\name\x1b]8;;\x1b\\"
        );
    }

    #[cfg(unix)]
    #[cfg(unix)]
    #[test]
    fn write_file_does_not_follow_a_preexisting_symlink() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.txt");
        std::fs::write(&target, b"original").unwrap();
        let tmp = dir.path().join("tmp");
        symlink(&target, &tmp).unwrap();

        let error = write_file(&tmp, b"new", None).unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
    }

    #[cfg(unix)]
    #[test]
    fn private_writes_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        atomic_write_private(&path, b"x").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn missing_pager_spawn_is_an_error() {
        assert!(spawn_pager("/definitely/missing/nmc-pager").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn nonzero_pager_exit_is_an_error() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "cat >/dev/null; exit 7"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();

        let error = finish_pager(child, stdin, "hello").unwrap_err();
        assert!(error.to_string().contains("status"), "{error:#}");
    }

    #[cfg(unix)]
    #[test]
    fn pager_broken_pipe_is_accepted() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "exit 0"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();

        finish_pager(child, stdin, &"x".repeat(1024 * 1024)).unwrap();
    }

    #[test]
    fn validates_portable_archive_paths() {
        assert!(validate_file_name("mod.zip").is_ok());
        assert!(validate_file_name("../mod.zip").is_err());
        assert!(validate_file_name("dir/mod.zip").is_err());
        assert!(validate_file_name("C:/mod.zip").is_err());
        assert!(validate_relative_path(".nmc/downloads/1/mod.zip").is_ok());
        assert!(validate_relative_path("../mod.zip").is_err());
        assert!(validate_relative_path("/tmp/mod.zip").is_err());
        assert!(validate_relative_path(".nmc\\downloads\\mod.zip").is_err());
    }

    #[test]
    fn validates_game_domains() {
        for valid in ["baldursgate3", "skyrimspecialedition", "game-1", "game_2"] {
            assert!(validate_game_domain(valid).is_ok(), "{valid}");
        }
        for invalid in [
            "", "../evil", "/tmp/x", "a/b", "a.b", "a b", "a?b", "a:b", "a\\b",
        ] {
            assert!(validate_game_domain(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn styles_folder_separators() {
        assert_eq!(
            styled_separators("Data/Sub/a.esp"),
            "Data\x1b[1;34m/\x1b[0mSub\x1b[1;34m/\x1b[0ma.esp"
        );
        assert_eq!(styled_separators("a.esp"), "a.esp");
    }
}
