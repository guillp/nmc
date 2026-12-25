//! GraphQL models and queries for the `NexusMods` v2 GraphQL API.
//!
//! The GraphQL API (`https://api.nexusmods.com/v2/graphql`) exposes data the
//! legacy v1 REST API does not, notably collections. It is queried over POST
//! with a JSON body of `{ "query": ..., "variables": ... }`.

// This module mirrors the GraphQL schema; not every field is consumed yet.
#![allow(dead_code)]

use serde::{Deserialize, Deserializer};

pub const COLLECTION_QUERY: &str = r"
query Collection($slug: String!) {
  collection(slug: $slug) {
    id
    slug
    name
    summary
    game { domainName }
    latestPublishedRevision {
      revisionNumber
      modCount
      totalSize
      adultContent
      modFiles {
        optional
        updatePolicy
        version
        file {
          fileId
          modId
          name
          version
          category
          sizeInBytes
          uri
          mod { name version }
        }
      }
    }
  }
}
";

pub const GAME_QUERY: &str = r"
query Game($domain: String!) {
  game(domainName: $domain) {
    id
    name
    domainName
  }
}
";

pub const MOD_QUERY: &str = r"
query Mod($modId: ID!, $gameId: ID!) {
  mod(modId: $modId, gameId: $gameId) {
    modId
    name
    version
    author
    summary
    pictureUrl
    adultContent
    status
  }
}
";

pub const MOD_FILES_QUERY: &str = r"
query ModFiles($modId: ID!, $gameId: ID!) {
  modFiles(modId: $modId, gameId: $gameId) {
    fileId
    modId
    name
    version
    category
    primary
    sizeInBytes
    uri
    detectedFileExtension
    date
  }
}
";

/// The envelope every GraphQL response uses.
#[derive(Debug, Deserialize)]
pub struct GraphQlResponse<T> {
    pub data: Option<T>,
    pub errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
pub struct GraphQlError {
    pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct ModData {
    #[serde(rename = "mod", default)]
    pub mod_: Option<Mod>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_field_names)]
pub struct Mod {
    pub mod_id: i64,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub picture_url: Option<String>,
    #[serde(default)]
    pub adult_content: Option<bool>,
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ModFilesData {
    #[serde(rename = "modFiles", default)]
    pub mod_files: Vec<ModFile>,
}

#[derive(Debug, Deserialize)]
pub struct GameData {
    #[serde(default)]
    pub game: Option<Game>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: i64,
    pub name: String,
    pub domain_name: String,
}

#[derive(Debug, Deserialize)]
pub struct CollectionData {
    #[serde(default)]
    pub collection: Option<Collection>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: i64,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub game: Option<GameRef>,
    #[serde(default)]
    pub latest_published_revision: Option<CollectionRevision>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameRef {
    pub domain_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRevision {
    pub revision_number: i64,
    #[serde(default)]
    pub mod_count: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_optional_u64")]
    pub total_size: Option<u64>,
    #[serde(default)]
    pub adult_content: Option<bool>,
    #[serde(default)]
    pub mod_files: Vec<CollectionRevisionMod>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRevisionMod {
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub update_policy: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    pub file: ModFile,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFile {
    pub file_id: i64,
    pub mod_id: i64,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub primary: i64,
    #[serde(default)]
    pub date: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_optional_u64")]
    pub size_in_bytes: Option<u64>,
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
    pub detected_file_extension: Option<String>,
    #[serde(rename = "mod", default)]
    pub mod_ref: Option<ModRef>,
}

#[derive(Debug, Deserialize)]
pub struct ModRef {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
}

/// `BigInt` scalars arrive as strings, but accept numbers too.
fn deserialize_optional_u64<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| match value {
        serde_json::Value::String(text) => text.parse().ok(),
        serde_json::Value::Number(number) => number.as_u64(),
        _ => None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_collection_response() {
        let json = r#"{
            "data": {
                "collection": {
                    "id": 239554,
                    "slug": "gdvcxt",
                    "name": "QoL & Extras",
                    "game": { "domainName": "baldursgate3" },
                    "latestPublishedRevision": {
                        "revisionNumber": 91,
                        "modCount": 2,
                        "totalSize": "47953548446",
                        "adultContent": true,
                        "modFiles": [
                            {
                                "optional": false,
                                "updatePolicy": "latest",
                                "version": "1.0.0",
                                "file": {
                                    "fileId": 111675,
                                    "modId": 20594,
                                    "name": "01 - MANTIS",
                                    "version": "1.0.0.0",
                                    "category": "MAIN",
                                    "sizeInBytes": "175817073",
                                    "uri": "01 - MANTIS-20594-1-0-0-0-1767989746.zip",
                                    "mod": { "name": "Mantis", "version": "1.0.0.0" }
                                }
                            },
                            {
                                "optional": true,
                                "version": "2.1",
                                "file": {
                                    "fileId": 99706,
                                    "modId": 3901,
                                    "name": "Aberrant Mind",
                                    "category": "MAIN",
                                    "sizeInBytes": 14872267,
                                    "uri": "0f/72/2d/0f722df3",
                                    "detectedFileExtension": "7z",
                                    "mod": { "name": "Aberrant Mind Sorcerer Subclass" }
                                }
                            }
                        ]
                    }
                }
            }
        }"#;
        let response: GraphQlResponse<CollectionData> = serde_json::from_str(json).unwrap();
        let collection = response.data.unwrap().collection.unwrap();
        assert_eq!(collection.slug, "gdvcxt");
        let revision = collection.latest_published_revision.unwrap();
        assert_eq!(revision.revision_number, 91);
        assert_eq!(revision.total_size, Some(47_953_548_446));
        assert_eq!(revision.mod_files.len(), 2);
        assert_eq!(revision.mod_files[0].file.mod_id, 20594);
        assert_eq!(revision.mod_files[0].file.size_in_bytes, Some(175_817_073));
        assert!(revision.mod_files[1].optional);
        assert_eq!(revision.mod_files[1].file.size_in_bytes, Some(14_872_267));
        assert_eq!(
            revision.mod_files[1]
                .file
                .detected_file_extension
                .as_deref(),
            Some("7z")
        );
    }
}
