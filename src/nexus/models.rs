//! Serde models for the NexusMods v1 REST API responses, plus the internal
//! representation of a resolved collection.
//!
//! Fields are deliberately permissive (`Option` + `#[serde(default)]`) so that
//! additive API changes do not break parsing.

// This module mirrors the API schema; not every field is consumed yet.
#![allow(dead_code)]

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GameInfo {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub domain_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserInfo {
    #[serde(default)]
    pub user_id: Option<u64>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub is_premium: bool,
    #[serde(default)]
    pub is_supporter: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModInfo {
    pub mod_id: u64,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub uploaded_by: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub picture_url: Option<String>,
    #[serde(default)]
    pub nexusmods_url: Option<String>,
    #[serde(default)]
    pub domain_name: Option<String>,
    #[serde(default)]
    pub adult: bool,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub available: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModFilesResponse {
    #[serde(default)]
    pub files: Vec<ModFile>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModFile {
    pub file_id: u64,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub category_id: Option<u64>,
    #[serde(default)]
    pub category_name: Option<String>,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub detected_file_extension: Option<String>,
    #[serde(default)]
    pub uploaded_timestamp: Option<i64>,
    #[serde(default)]
    pub mod_version: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl ModFile {
    /// True for files the API categorises as optional.
    pub fn is_optional(&self) -> bool {
        self.category_name.as_deref() == Some("OPTIONAL")
    }

    /// True for files that are no longer served by the API.
    pub fn is_removed(&self) -> bool {
        matches!(
            self.category_name.as_deref(),
            Some("REMOVED") | Some("DELETED") | Some("NONEXISTENT")
        )
    }

    /// True for superseded files kept around for history.
    pub fn is_historical(&self) -> bool {
        matches!(
            self.category_name.as_deref(),
            Some("OLD_VERSION") | Some("ARCHIVED")
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DownloadLink {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub short_name: Option<String>,
    #[serde(rename = "URI")]
    pub uri: String,
}

/// A collection revision resolved from the GraphQL API.
#[derive(Debug, Clone)]
pub struct CollectionManifest {
    pub slug: String,
    pub name: Option<String>,
    /// Game domain the collection belongs to, when the API reported it.
    pub game: Option<String>,
    pub revision: u64,
    pub mods: Vec<CollectionModEntry>,
}

/// One mod entry of a collection revision.
#[derive(Debug, Clone)]
pub struct CollectionModEntry {
    pub mod_id: u64,
    pub file_id: Option<u64>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub optional: bool,
    pub category: Option<String>,
    pub size: Option<u64>,
    pub file_name: Option<String>,
}
