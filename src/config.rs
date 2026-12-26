//! Global nmc configuration, stored at `~/.config/nmc/config.toml`.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::util;

/// Environment variable holding the `NexusMods` session cookie(s).
pub const COOKIES_ENV: &str = "NEXUSMODS_COOKIES";
/// Environment variable holding the `NexusMods` API key.
pub const API_KEY_ENV: &str = "NEXUS_API_KEY";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Session cookie for www.nexusmods.com, used for non-premium downloads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookies: Option<String>,
}

impl Config {
    /// Path to the global config file.
    pub fn path() -> Result<PathBuf> {
        let dir = dirs::config_dir().context("could not determine the user config directory")?;
        Ok(dir.join("nmc").join("config.toml"))
    }

    /// Load the config, returning defaults when the file does not exist.
    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        warn_if_world_readable(&path);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        let cfg =
            toml::from_str(&text).with_context(|| format!("failed to parse {}", path.display()))?;
        Ok(cfg)
    }

    /// Persist the config to disk.
    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
            }
        }
        let text = toml::to_string_pretty(self)?;
        util::atomic_write_private(&path, text.as_bytes())?;
        Ok(())
    }

    /// Resolve the effective API key.
    pub fn api_key(&self) -> Option<String> {
        resolve(&[API_KEY_ENV], self.api_key.as_deref())
    }

    /// Resolve the effective session cookie.
    pub fn cookies(&self) -> Option<String> {
        resolve(&[COOKIES_ENV], self.cookies.as_deref())
    }
}

/// Warn when the config file is readable by other local users.
fn warn_if_world_readable(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(path)
            && metadata.permissions().mode() & 0o077 != 0
        {
            util::print_warning(&format!(
                "{} is readable by other users; run `chmod 600 {}` to protect your credentials",
                path.display(),
                path.display()
            ));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

/// Environment variables take precedence over the stored value.
fn resolve(vars: &[&str], stored: Option<&str>) -> Option<String> {
    resolve_with(vars, stored, |var| std::env::var(var).ok())
}

fn resolve_with(
    vars: &[&str],
    stored: Option<&str>,
    mut getenv: impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    for var in vars {
        if let Some(value) = getenv(var) {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    stored
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_values_are_trimmed_and_filtered() {
        assert_eq!(resolve(&[], Some("  abc  ")), Some("abc".to_string()));
        assert_eq!(resolve(&[], Some("   ")), None);
        assert_eq!(resolve(&[], None), None);
    }

    #[test]
    fn api_key_resolution_only_uses_nexus_api_key() {
        let mut requested = Vec::new();
        let value = resolve_with(&[API_KEY_ENV], None, |var| {
            requested.push(var.to_string());
            None
        });
        assert_eq!(value, None);
        assert_eq!(requested, ["NEXUS_API_KEY"]);

        let value = resolve_with(&[API_KEY_ENV], None, |var| {
            assert_eq!(var, "NEXUS_API_KEY");
            Some("  test-key-12345  ".to_string())
        });
        assert_eq!(value.as_deref(), Some("test-key-12345"));
    }
}
