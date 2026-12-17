//! Parsing of the various ways a user can refer to a mod or collection:
//! website URLs, `nxm://` links, bare numeric mod ids, and bare collection slugs.

use anyhow::{Result, anyhow, bail};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Mod {
        /// Game domain, when it could be derived from the input.
        game: Option<String>,
        id: u64,
        file_id: Option<u64>,
    },
    Collection {
        game: Option<String>,
        slug: String,
    },
}

/// Parse a user-supplied target string.
pub fn parse(input: &str) -> Result<Target> {
    let input = input.trim();
    if input.is_empty() {
        bail!("no mod or collection specified");
    }
    if let Some(rest) = input.strip_prefix("nxm://") {
        return parse_nxm(rest);
    }
    if input.starts_with("http://") || input.starts_with("https://") {
        return parse_web_url(input);
    }
    if let Ok(id) = input.parse::<u64>() {
        return Ok(Target::Mod {
            game: None,
            id,
            file_id: None,
        });
    }
    // Anything else is treated as a collection slug.
    Ok(Target::Collection {
        game: None,
        slug: input.to_string(),
    })
}

fn parse_nxm(rest: &str) -> Result<Target> {
    let url = Url::parse(&format!("nxm://{rest}"))?;
    let game = url.host_str().map(str::to_string);
    let segments: Vec<&str> = url
        .path_segments()
        .map(|segments| segments.collect())
        .unwrap_or_default();
    if segments.first() == Some(&"mods") {
        let id = segments
            .get(1)
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| anyhow!("invalid nxm link: {rest}"))?;
        let file_id = if segments.get(2) == Some(&"files") {
            segments.get(3).and_then(|s| s.parse::<u64>().ok())
        } else {
            None
        };
        return Ok(Target::Mod { game, id, file_id });
    }
    bail!("unsupported nxm link: {rest}")
}

fn parse_web_url(input: &str) -> Result<Target> {
    let url = Url::parse(input)?;
    if url.scheme() != "https" {
        bail!("NexusMods URLs must use HTTPS: {input}");
    }
    let host = url.host_str().unwrap_or_default();
    if host != "nexusmods.com" && !host.ends_with(".nexusmods.com") {
        bail!("not a NexusMods URL: {input}");
    }
    let segments: Vec<String> = url
        .path_segments()
        .map(|segments| segments.map(str::to_string).collect())
        .unwrap_or_default();
    let file_id = url
        .query_pairs()
        .find(|(key, _)| key == "file_id")
        .and_then(|(_, value)| value.parse::<u64>().ok());

    // https://www.nexusmods.com/{game}/mods/{id}
    if segments.len() >= 3 && segments[1] == "mods" {
        let id = segments[2]
            .parse::<u64>()
            .map_err(|_| anyhow!("invalid mod id in URL: {input}"))?;
        return Ok(Target::Mod {
            game: Some(segments[0].clone()),
            id,
            file_id,
        });
    }
    // https://www.nexusmods.com/games/{game}/collections/{slug}
    if segments.len() >= 4 && segments[0] == "games" && segments[2] == "collections" {
        return Ok(Target::Collection {
            game: Some(segments[1].clone()),
            slug: segments[3].clone(),
        });
    }
    // https://www.nexusmods.com/{game}/collections/{slug}
    if segments.len() >= 3 && segments[1] == "collections" {
        return Ok(Target::Collection {
            game: Some(segments[0].clone()),
            slug: segments[2].clone(),
        });
    }
    bail!("could not understand NexusMods URL: {input}")
}

/// The website URL of a mod's page.
pub fn mod_page(game: &str, id: u64) -> String {
    format!("https://www.nexusmods.com/{game}/mods/{id}")
}

/// The website URL of a collection's page.
pub fn collection_page(game: &str, slug: &str) -> String {
    format!("https://www.nexusmods.com/games/{game}/collections/{slug}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_number_is_a_mod() {
        assert_eq!(
            parse("1234").unwrap(),
            Target::Mod {
                game: None,
                id: 1234,
                file_id: None
            }
        );
    }

    #[test]
    fn bare_word_is_a_collection() {
        assert_eq!(
            parse("my-collection").unwrap(),
            Target::Collection {
                game: None,
                slug: "my-collection".into()
            }
        );
    }

    #[test]
    fn mod_url() {
        assert_eq!(
            parse("https://www.nexusmods.com/baldursgate3/mods/1234").unwrap(),
            Target::Mod {
                game: Some("baldursgate3".into()),
                id: 1234,
                file_id: None
            }
        );
    }

    #[test]
    fn mod_url_with_file_id() {
        assert_eq!(
            parse("https://www.nexusmods.com/baldursgate3/mods/1234?tab=files&file_id=5678")
                .unwrap(),
            Target::Mod {
                game: Some("baldursgate3".into()),
                id: 1234,
                file_id: Some(5678)
            }
        );
    }

    #[test]
    fn collection_urls() {
        let expected = Target::Collection {
            game: Some("baldursgate3".into()),
            slug: "abc123".into(),
        };
        assert_eq!(
            parse("https://www.nexusmods.com/games/baldursgate3/collections/abc123").unwrap(),
            expected
        );
        assert_eq!(
            parse("https://www.nexusmods.com/baldursgate3/collections/abc123").unwrap(),
            expected
        );
    }

    #[test]
    fn nxm_link() {
        assert_eq!(
            parse("nxm://baldursgate3/mods/1234/files/5678?key=abc&expires=123").unwrap(),
            Target::Mod {
                game: Some("baldursgate3".into()),
                id: 1234,
                file_id: Some(5678)
            }
        );
    }

    #[test]
    fn rejects_foreign_host() {
        assert!(parse("https://example.com/baldursgate3/mods/1").is_err());
        assert!(parse("https://evilnexusmods.com/baldursgate3/mods/1").is_err());
        assert!(parse("https://notnexusmods.com/baldursgate3/mods/1").is_err());
        assert!(parse("http://www.nexusmods.com/baldursgate3/mods/1").is_err());
        assert!(parse("https://nexusmods.com/baldursgate3/mods/1").is_ok());
        assert!(parse("https://www.nexusmods.com/baldursgate3/mods/1").is_ok());
    }

    #[test]
    fn page_urls() {
        assert_eq!(
            mod_page("baldursgate3", 522),
            "https://www.nexusmods.com/baldursgate3/mods/522"
        );
        assert_eq!(
            collection_page("baldursgate3", "gdvcxt"),
            "https://www.nexusmods.com/games/baldursgate3/collections/gdvcxt"
        );
    }
}
