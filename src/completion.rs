use std::ffi::OsStr;
use std::path::PathBuf;

use clap::builder::StyledStr;
use clap_complete::CompletionCandidate;

use crate::lockfile::LockFile;
use crate::manifest::Manifest;
use crate::nexus::models::GameInfo;
use crate::project::{LockedProject, Project};
use crate::util;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    value: String,
    help: Option<String>,
}

fn upsert(candidates: &mut Vec<Candidate>, value: String, help: Option<String>) {
    if let Some(existing) = candidates
        .iter_mut()
        .find(|candidate| candidate.value == value)
    {
        if help.is_some() {
            existing.help = help;
        }
    } else {
        candidates.push(Candidate { value, help });
    }
}

fn render(current: &OsStr, mut candidates: Vec<Candidate>) -> Vec<CompletionCandidate> {
    let Some(prefix) = current.to_str() else {
        return Vec::new();
    };
    candidates.retain(|candidate| candidate.value.starts_with(prefix));
    candidates.sort_by(|a, b| util::natural_cmp(&a.value, &b.value));
    candidates.dedup_by(|a, b| a.value == b.value);
    candidates
        .into_iter()
        .map(|candidate| {
            let mut completion = CompletionCandidate::new(candidate.value);
            if let Some(help) = candidate.help {
                completion = completion.help(Some(StyledStr::from(util::sanitize(&help))));
            }
            completion
        })
        .collect()
}

fn project_start() -> PathBuf {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "-C" || arg == "--project" {
            return args
                .next()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
        }
        let Some(text) = arg.to_str() else {
            continue;
        };
        if let Some(path) = text.strip_prefix("--project=") {
            return PathBuf::from(path);
        }
        if text.len() > 2
            && let Some(path) = text.strip_prefix("-C")
        {
            return PathBuf::from(path);
        }
    }
    PathBuf::from(".")
}

fn metadata() -> (Option<Manifest>, Option<LockFile>) {
    let start = project_start();
    if let Ok(project) = Project::load_at(&start) {
        let Project { manifest, lock, .. } = project;
        return (Some(manifest), lock);
    }
    if let Ok(Some(locked)) = LockedProject::try_load_at(&start) {
        return (None, Some(locked.lock));
    }
    (None, None)
}

fn mod_candidates(manifest: Option<&Manifest>, lock: Option<&LockFile>) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    if let Some(manifest) = manifest {
        for entry in &manifest.mods {
            upsert(
                &mut candidates,
                entry.id.to_string(),
                Some(
                    entry
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("Mod {}", entry.id)),
                ),
            );
        }
    }
    if let Some(lock) = lock {
        for entry in &lock.mods {
            upsert(
                &mut candidates,
                entry.id.to_string(),
                Some(entry.name.clone()),
            );
        }
    }
    candidates
}

fn collection_candidates(manifest: Option<&Manifest>, lock: Option<&LockFile>) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    if let Some(manifest) = manifest {
        for collection in &manifest.collections {
            upsert(
                &mut candidates,
                collection.slug.clone(),
                Some(
                    collection
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("Collection revision {}", collection.revision)),
                ),
            );
        }
    }
    if let Some(lock) = lock {
        for collection in &lock.collections {
            upsert(
                &mut candidates,
                collection.slug.clone(),
                Some(
                    collection
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("Collection revision {}", collection.revision)),
                ),
            );
        }
    }
    candidates
}

fn file_candidates(manifest: Option<&Manifest>, lock: Option<&LockFile>) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    if let Some(manifest) = manifest {
        for entry in &manifest.mods {
            let help = Some(
                entry
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("Mod {}", entry.id)),
            );
            for file_id in entry.effective_file_ids() {
                upsert(&mut candidates, file_id.to_string(), help.clone());
            }
        }
        for file_id in manifest.files.keys() {
            upsert(&mut candidates, file_id.to_string(), None);
        }
    }
    if let Some(lock) = lock {
        for entry in &lock.mods {
            for file in &entry.files {
                upsert(
                    &mut candidates,
                    file.file_id.to_string(),
                    Some(format!("{} — {}", entry.name, file.name)),
                );
            }
        }
    }
    candidates
}

fn game_candidates(current_game: Option<&str>, games: &[GameInfo]) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    if let Some(domain) = current_game {
        upsert(
            &mut candidates,
            domain.to_string(),
            Some("Current project".to_string()),
        );
    }
    for game in games {
        if game.domain_name.is_empty() {
            continue;
        }
        upsert(
            &mut candidates,
            game.domain_name.clone(),
            Some(
                game.name
                    .clone()
                    .unwrap_or_else(|| game.domain_name.clone()),
            ),
        );
    }
    candidates
}

pub fn complete_mods(current: &OsStr) -> Vec<CompletionCandidate> {
    let (manifest, lock) = metadata();
    render(current, mod_candidates(manifest.as_ref(), lock.as_ref()))
}

pub fn complete_targets(current: &OsStr) -> Vec<CompletionCandidate> {
    let (manifest, lock) = metadata();
    let mut candidates = mod_candidates(manifest.as_ref(), lock.as_ref());
    candidates.extend(collection_candidates(manifest.as_ref(), lock.as_ref()));
    render(current, candidates)
}

pub fn complete_files(current: &OsStr) -> Vec<CompletionCandidate> {
    let (manifest, lock) = metadata();
    render(current, file_candidates(manifest.as_ref(), lock.as_ref()))
}

pub fn complete_games(current: &OsStr) -> Vec<CompletionCandidate> {
    let (manifest, lock) = metadata();
    let current_game = manifest
        .as_ref()
        .map(|manifest| manifest.project.game.as_str())
        .or_else(|| lock.as_ref().map(|lock| lock.game.as_str()));
    let games = match crate::commands::nexus_client().and_then(|client| client.games()) {
        Ok(games) => games,
        Err(error) => {
            crate::vlog!("game completion failed: {error:#}");
            Vec::new()
        }
    };
    render(current, game_candidates(current_game, &games))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_filters_sorts_and_adds_help() {
        let candidates = vec![
            Candidate {
                value: "123".into(),
                help: Some("Later".into()),
            },
            Candidate {
                value: "12".into(),
                help: Some("First\u{1b}[31m".into()),
            },
            Candidate {
                value: "abc".into(),
                help: None,
            },
        ];
        let completions = render(OsStr::new("12"), candidates);
        assert_eq!(completions.len(), 2);
        assert_eq!(completions[0].get_value(), "12");
        assert_eq!(completions[1].get_value(), "123");
        assert_eq!(completions[0].get_help().unwrap().to_string(), "First[31m");
    }

    #[test]
    fn games_include_the_current_project_and_api_domains() {
        let games = vec![
            GameInfo {
                name: Some("Baldur's Gate 3".into()),
                domain_name: "baldursgate3".into(),
            },
            GameInfo {
                name: Some("Skyrim Special Edition".into()),
                domain_name: "skyrimspecialedition".into(),
            },
        ];
        let completions = render(
            OsStr::new(""),
            game_candidates(Some("baldursgate3"), &games),
        );
        assert_eq!(completions.len(), 2);
        assert_eq!(completions[0].get_value(), "baldursgate3");
        assert_eq!(
            completions[0].get_help().unwrap().to_string(),
            "Baldur's Gate 3"
        );
        assert_eq!(completions[1].get_value(), "skyrimspecialedition");
    }
}
