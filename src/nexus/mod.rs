//! A thin blocking client for the `NexusMods` APIs.
//!
//! * The **v2 GraphQL API** is used for mod metadata, file lists, game ids and
//!   collections.
//! * The legacy **v1 REST API** is used only for premium download links and
//!   API key validation.
//!
//! The API key is optional; without one, requests are subject to stricter rate
//! limiting.

pub mod cache;
pub mod graphql;
pub mod models;
pub mod url;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ::url::Url;
use anyhow::{Context, Result, bail};
use cap_std::{ambient_authority, fs::Dir};
use reqwest::Method;
use reqwest::StatusCode;
use reqwest::blocking::Client as HttpClient;
use serde::de::DeserializeOwned;

use crate::{config::API_KEY_ENV, error::Error};
use models::{
    CollectionManifest, CollectionModEntry, DownloadLink, GameInfo, ModFile, ModFilesResponse,
    ModInfo, UserInfo,
};

pub const DEFAULT_BASE: &str = "https://api.nexusmods.com/v1";
pub const DEFAULT_GRAPHQL: &str = "https://api.nexusmods.com/v2/graphql";

const GAMES_CACHE_KIND: &str = "list";
const GAMES_CACHE_GAME: &str = "_games";
const GAMES_CACHE_MOD_ID: u64 = 0;

/// The website endpoint that mints a download URL for a signed-in user.
pub const WEB_DOWNLOAD_URL: &str =
    "https://www.nexusmods.com/Core/Libs/Common/Managers/Downloads?GenerateDownloadUrl";

/// The website homepage, used to check whether a session cookie is valid.
pub const WEB_HOME_URL: &str = "https://www.nexusmods.com/";

/// Homepage markup that is only present when the session is signed in.
const PROFILE_MARKER: &str = "data-testid=\"profile-image\"";
const WEB_COOKIE_HOST: &str = "www.nexusmods.com";

fn validate_web_download_url(url: &Url) -> Result<()> {
    if url.scheme() != "https" {
        bail!("web downloads require HTTPS");
    }
    if !url.username().is_empty() || url.password().is_some() {
        bail!("web download URLs cannot contain user information");
    }
    let host = url.host_str().context("web download URL has no host")?;
    if host != "nexusmods.com"
        && !host.ends_with(".nexusmods.com")
        && host != "nexus-cdn.com"
        && !host.ends_with(".nexus-cdn.com")
    {
        bail!("web download host is not approved: {host}");
    }
    if url.port_or_known_default() != Some(443) {
        bail!("web downloads require the default HTTPS port");
    }
    Ok(())
}

fn is_web_cookie_origin(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some(WEB_COOKIE_HOST)
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
}

fn parse_download_url(url: &str, via_web: bool) -> Result<Url> {
    let parsed = Url::parse(url).context("invalid download URL")?;
    if parsed.scheme() != "https" {
        bail!("downloads require HTTPS");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("download URLs cannot contain user information");
    }
    if via_web {
        validate_web_download_url(&parsed)?;
    }
    Ok(parsed)
}

fn redacted_download_url(url: &Url) -> String {
    let mut redacted = url.clone();
    redacted.set_query(None);
    redacted.set_fragment(None);
    redacted.to_string()
}

fn validate_api_redirect(next: &Url, previous: &Url) -> Result<()> {
    if next.scheme() != "https" {
        bail!("API redirects require HTTPS");
    }
    if next.host_str() != previous.host_str()
        || next.port_or_known_default() != previous.port_or_known_default()
        || next.scheme() != previous.scheme()
    {
        bail!("cross-origin API redirects are refused to protect the API key");
    }
    Ok(())
}

fn api_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > 10 {
            return attempt.error("too many redirects");
        }
        let Some(previous) = attempt.previous().last() else {
            return attempt.error("API redirect has no previous URL");
        };
        if let Err(error) = validate_api_redirect(attempt.url(), previous) {
            return attempt.error(error.to_string());
        }
        attempt.follow()
    })
}

fn web_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > 10 {
            return attempt.error("too many redirects");
        }
        if let Err(error) = validate_web_download_url(attempt.url()) {
            return attempt.error(error.to_string());
        }
        // Reqwest removes Cookie and other sensitive headers whenever the
        // origin changes. Initial requests are separately restricted by
        // `is_web_cookie_origin`.
        attempt.follow()
    })
}

/// A browser-like User-Agent, required by the website download endpoint.
pub const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:156.0) Gecko/20100101 Firefox/156.0";

/// The User-Agent nmc sends on API requests.
const USER_AGENT: &str = concat!("nmc/", env!("CARGO_PKG_VERSION"));

/// A resolved download URL and where it came from.
#[derive(Debug, Clone)]
pub struct DownloadSource {
    pub url: String,
    /// True when the URL came from the website endpoint (cookie-authenticated).
    pub via_web: bool,
}

pub struct NexusClient {
    http: HttpClient,
    download_http: HttpClient,
    web_http: HttpClient,
    base: String,
    graphql_url: String,
    api_key: Option<String>,
    cookies: Option<String>,
    game_ids: Mutex<HashMap<String, u64>>,
    /// Whether the API download-link endpoint is usable. `None` until the first
    /// attempt; once it fails we stop trying and use the website for every file.
    api_downloads: Mutex<Option<bool>>,
    /// Serializes the first API download-link probe.
    api_probe: Mutex<()>,
    /// Optional on-disk cache of mod metadata.
    cache: Option<cache::ModCache>,
    /// When set, ignore the cache and re-fetch (used by `update`).
    refresh: bool,
}

impl NexusClient {
    /// Create a client. The API key and session cookie are both optional.
    pub fn new(api_key: Option<String>, cookies: Option<String>) -> Result<Self> {
        let http = HttpClient::builder()
            .user_agent(USER_AGENT)
            .http1_title_case_headers()
            .https_only(true)
            .redirect(api_redirect_policy())
            .build()
            .context("failed to build the HTTP client")?;
        let download_http = HttpClient::builder()
            .user_agent(USER_AGENT)
            .http1_title_case_headers()
            .https_only(true)
            .build()
            .context("failed to build the download HTTP client")?;
        let web_http = HttpClient::builder()
            .user_agent(USER_AGENT)
            .http1_title_case_headers()
            .https_only(true)
            .redirect(web_redirect_policy())
            .build()
            .context("failed to build the web HTTP client")?;
        crate::vlog!(
            "API key: {}",
            if api_key.is_some() {
                "configured"
            } else {
                "not configured (stricter rate limits)"
            }
        );
        crate::vlog!(
            "session cookie: {}",
            if cookies.is_some() {
                "configured"
            } else {
                "not configured (non-premium downloads unavailable)"
            }
        );
        Ok(Self {
            http,
            download_http,
            web_http,
            base: DEFAULT_BASE.to_string(),
            graphql_url: DEFAULT_GRAPHQL.to_string(),
            api_key,
            cookies,
            game_ids: Mutex::new(HashMap::new()),
            api_downloads: Mutex::new(None),
            api_probe: Mutex::new(()),
            cache: None,
            refresh: false,
        })
    }

    /// Cache mod metadata under `dir` for `ttl`.
    pub fn with_cache(mut self, dir: PathBuf, ttl: Duration) -> Self {
        self.cache = Some(cache::ModCache::new(dir, ttl));
        self
    }

    /// Ignore any cached metadata and re-fetch from the API.
    pub fn refreshing(mut self) -> Self {
        self.refresh = true;
        self
    }

    /// Start a request, attaching the API key when one is configured.
    fn request(&self, method: Method, url: &str) -> reqwest::blocking::RequestBuilder {
        let request = self
            .http
            .request(method, url)
            .header("Accept", "application/json");
        match &self.api_key {
            Some(key) => request.header("apikey", key),
            None => request,
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        crate::vlog!("GET {url}");
        let response = self
            .request(Method::GET, &url)
            .send()
            .with_context(|| format!("GET {url} failed"))?;
        let status = response.status();
        crate::vlog!("  -> HTTP {status}");
        let body = response.text().unwrap_or_default();
        if !status.is_success() {
            return Err(self.api_error("GET", &url, status, &body).into());
        }
        serde_json::from_str(&body)
            .with_context(|| format!("could not parse the response from GET {url}"))
    }

    /// Run a GraphQL query and return its `data` payload.
    pub fn graphql<T: DeserializeOwned>(
        &self,
        operation: &str,
        query: &str,
        variables: &serde_json::Value,
    ) -> Result<T> {
        let body = serde_json::json!({ "query": query, "variables": variables });
        crate::vlog!("POST {} (query `{operation}`)", self.graphql_url);
        crate::vlog!("  variables: {variables}");
        // The public GraphQL queries used here need no authentication, and
        // sending an invalid API key would make them fail, so it is omitted.
        let response = self
            .http
            .post(&self.graphql_url)
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .with_context(|| format!("POST {} failed", self.graphql_url))?;
        let status = response.status();
        crate::vlog!("  -> HTTP {status}");
        let text = response.text().unwrap_or_default();
        if !status.is_success() {
            return Err(self
                .api_error("POST", &self.graphql_url, status, &text)
                .into());
        }
        let parsed: graphql::GraphQlResponse<T> = serde_json::from_str(&text)
            .with_context(|| format!("could not parse the GraphQL response for `{operation}`"))?;
        if let Some(errors) = parsed.errors.filter(|errors| !errors.is_empty()) {
            let message = errors
                .iter()
                .map(|error| error.message.clone())
                .collect::<Vec<_>>()
                .join("; ");
            return Err(Error::GraphQl {
                operation: operation.to_string(),
                message,
            }
            .into());
        }
        parsed
            .data
            .ok_or_else(|| anyhow::anyhow!("the GraphQL `{operation}` query returned no data"))
    }

    /// Validate the API key and return the associated user.
    pub fn validate(&self) -> Result<UserInfo> {
        self.get("/users/validate.json")
    }

    /// Check whether the session cookie is accepted by the website.
    ///
    /// Loads the homepage with browser-like headers and looks for the user
    /// profile element that the site renders only for a signed-in session.
    /// Returns `Ok(true)` when signed in, `Ok(false)` when the site treats the
    /// request as signed out, and an error for transport or HTTP failures (for
    /// example a bot challenge).
    pub fn check_cookie(&self) -> Result<bool> {
        let cookies = self.cookies.clone().ok_or(Error::MissingCookies {
            env: crate::config::COOKIES_ENV,
        })?;
        crate::vlog!("GET {WEB_HOME_URL} (cookie check)");
        let response = self
            .web_http
            .get(WEB_HOME_URL)
            .header("User-Agent", BROWSER_USER_AGENT)
            .header("Cookie", cookies)
            .header(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .header("Accept-Language", "en-US,en;q=0.5")
            .header("Sec-Fetch-Dest", "document")
            .header("Sec-Fetch-Mode", "navigate")
            .header("Sec-Fetch-Site", "none")
            .header("Sec-Fetch-User", "?1")
            .header("Upgrade-Insecure-Requests", "1")
            .send()
            .with_context(|| format!("GET {WEB_HOME_URL} failed"))?;
        let status = response.status();
        crate::vlog!("  -> HTTP {status}");
        let body = response.text().unwrap_or_default();
        if !status.is_success() {
            bail!("the website returned HTTP {status} for the homepage (a bot challenge?)");
        }
        Ok(body.contains(PROFILE_MARKER))
    }

    /// Fail early when the client cannot download anything.
    ///
    /// Either a session cookie is configured (the website endpoint serves free
    /// accounts too), or the API key belongs to a premium member. Call this
    /// before any other work in a download batch, so the user gets one clear
    /// message instead of a failure per file after the mod list was fetched.
    pub fn ensure_can_download(&self) -> Result<()> {
        if self.cookies.is_some() {
            crate::vlog!("session cookie configured; website downloads are available");
            return Ok(());
        }
        if self.api_key.is_none() {
            return Err(Error::MissingCookies {
                env: crate::config::COOKIES_ENV,
            }
            .into());
        }
        let user = self.validate().with_context(|| {
            "could not verify the API key while checking download capabilities; run `nmc config check`"
        })?;
        if user.is_premium {
            crate::vlog!(
                "API key belongs to premium user `{}`",
                user.name.as_deref().unwrap_or("unknown")
            );
            Ok(())
        } else {
            Err(Error::NotPremium {
                env: crate::config::COOKIES_ENV,
            }
            .into())
        }
    }

    /// Fetch mod metadata. Uses the GraphQL API, which does not require an API key.
    pub fn mod_info(&self, game: &str, mod_id: u64) -> Result<ModInfo> {
        crate::util::validate_game_domain(game)?;
        if let Some(cache) = &self.cache
            && !self.refresh
            && let Some(info) = cache.get::<ModInfo>("info", game, mod_id)
        {
            crate::vlog!("cache hit: mod {mod_id} info");
            return Ok(info);
        }
        let game_id = self.game_id(game)?;
        let data: graphql::ModData = self.graphql(
            "mod",
            graphql::MOD_QUERY,
            &serde_json::json!({ "modId": mod_id, "gameId": game_id }),
        )?;
        let info = data
            .mod_
            .ok_or_else(|| Error::NotFound(format!("mod {mod_id}")))?;
        let info = ModInfo {
            mod_id: info.mod_id.max(0).cast_unsigned(),
            name: info.name,
            version: info.version,
            author: info.author,
            uploaded_by: None,
            summary: info.summary,
            picture_url: info.picture_url,
            nexusmods_url: Some(format!("https://www.nexusmods.com/{game}/mods/{mod_id}")),
            domain_name: Some(game.to_string()),
            adult: info.adult_content.unwrap_or(false),
            status: info.status,
            available: None,
        };
        if let Some(cache) = &self.cache {
            cache.put("info", game, mod_id, &info);
        }
        Ok(info)
    }

    /// List a mod's files. Uses the GraphQL API, which does not require an API key.
    pub fn mod_files(&self, game: &str, mod_id: u64) -> Result<ModFilesResponse> {
        crate::util::validate_game_domain(game)?;
        if let Some(cache) = &self.cache
            && !self.refresh
            && let Some(files) = cache.get::<ModFilesResponse>("files", game, mod_id)
        {
            crate::vlog!("cache hit: mod {mod_id} files");
            return Ok(files);
        }
        let game_id = self.game_id(game)?;
        let data: graphql::ModFilesData = self.graphql(
            "modFiles",
            graphql::MOD_FILES_QUERY,
            &serde_json::json!({ "modId": mod_id, "gameId": game_id }),
        )?;
        let files = data
            .mod_files
            .into_iter()
            .map(|file| ModFile {
                file_id: file.file_id.max(0).cast_unsigned(),
                name: file.name,
                version: file.version,
                category_id: None,
                category_name: file.category,
                is_primary: file.primary != 0,
                size: file.size_in_bytes,
                file_name: file.uri,
                detected_file_extension: file.detected_file_extension,
                uploaded_timestamp: file.date,
                mod_version: None,
                description: None,
            })
            .filter(|file| !file.is_removed())
            .collect();
        let response = ModFilesResponse { files };
        if let Some(cache) = &self.cache {
            cache.put("files", game, mod_id, &response);
        }
        Ok(response)
    }

    /// Ask for download links for a specific file. Requires premium membership.
    pub fn download_links(
        &self,
        game: &str,
        mod_id: u64,
        file_id: u64,
    ) -> Result<Vec<DownloadLink>> {
        crate::util::validate_game_domain(game)?;
        let url = format!(
            "{}/games/{game}/mods/{mod_id}/files/{file_id}/download_link.json",
            self.base
        );
        crate::vlog!("GET {url}");
        let response = self
            .request(Method::GET, &url)
            .send()
            .with_context(|| format!("GET {url} failed"))?;
        let status = response.status();
        crate::vlog!("  -> HTTP {status}");
        let body = response.text().unwrap_or_default();
        if status == StatusCode::FORBIDDEN {
            return Err(Error::PremiumRequired.into());
        }
        if !status.is_success() {
            return Err(self.api_error("GET", &url, status, &body).into());
        }
        serde_json::from_str(&body)
            .with_context(|| format!("could not parse the download links from GET {url}"))
    }

    /// Resolve a collection's latest published revision via the GraphQL API.
    pub fn collection(&self, slug: &str) -> Result<CollectionManifest> {
        let data: graphql::CollectionData = self.graphql(
            "collection",
            graphql::COLLECTION_QUERY,
            &serde_json::json!({ "slug": slug }),
        )?;

        let collection = data
            .collection
            .ok_or_else(|| Error::NotFound(format!("collection `{slug}`")))?;
        let revision = collection
            .latest_published_revision
            .ok_or_else(|| anyhow::anyhow!("collection `{slug}` has no published revision"))?;

        let mods = revision
            .mod_files
            .into_iter()
            .map(|entry| {
                let file = entry.file;
                let name = file
                    .mod_ref
                    .as_ref()
                    .map(|mod_ref| mod_ref.name.clone())
                    .or_else(|| Some(file.name.clone()));
                let version = file
                    .mod_ref
                    .as_ref()
                    .and_then(|mod_ref| mod_ref.version.clone())
                    .or_else(|| file.version.clone());
                CollectionModEntry {
                    mod_id: file.mod_id.max(0).cast_unsigned(),
                    file_id: Some(file.file_id.max(0).cast_unsigned()),
                    name,
                    version,
                    optional: entry.optional,
                    category: file.category,
                    size: file.size_in_bytes,
                    file_name: file.uri,
                }
            })
            .collect();

        Ok(CollectionManifest {
            slug: collection.slug,
            name: Some(collection.name),
            game: collection.game.map(|game| game.domain_name),
            revision: revision.revision_number.max(0).cast_unsigned(),
            mods,
        })
    }

    /// Build an API error, adding a hint when a 401 is caused by a missing key.
    fn api_error(&self, method: &'static str, url: &str, status: StatusCode, body: &str) -> Error {
        let mut message = extract_message(body, status);
        if status == StatusCode::UNAUTHORIZED && self.api_key.is_none() {
            let _ = write!(
                message,
                " — no API key is configured; run `nmc config set-key <KEY>` or set {API_KEY_ENV}"
            );
        }
        Error::Api {
            method,
            url: url.to_string(),
            status: status.as_u16(),
            message,
        }
    }

    pub fn games(&self) -> Result<Vec<GameInfo>> {
        self.games_with(|| self.fetch_games())
    }

    fn games_with(&self, fetch: impl FnOnce() -> Result<Vec<GameInfo>>) -> Result<Vec<GameInfo>> {
        if let Some(cache) = &self.cache
            && !self.refresh
            && let Some(games) =
                cache.get::<Vec<GameInfo>>(GAMES_CACHE_KIND, GAMES_CACHE_GAME, GAMES_CACHE_MOD_ID)
        {
            return Ok(games);
        }
        if self.api_key.is_none() {
            bail!("game catalog completion requires a NexusMods API key");
        }
        let games = fetch()?;
        let games: Vec<GameInfo> = games
            .into_iter()
            .filter(|game| crate::util::validate_game_domain(&game.domain_name).is_ok())
            .collect();
        if let Some(cache) = &self.cache {
            cache.put(
                GAMES_CACHE_KIND,
                GAMES_CACHE_GAME,
                GAMES_CACHE_MOD_ID,
                &games,
            );
        }
        Ok(games)
    }

    fn fetch_games(&self) -> Result<Vec<GameInfo>> {
        let url = format!("{}/games.json", self.base);
        crate::vlog!("GET {url}");
        let response = self
            .request(Method::GET, &url)
            .timeout(Duration::from_secs(5))
            .send()
            .with_context(|| format!("GET {url} failed"))?;
        let status = response.status();
        let body = response.text().unwrap_or_default();
        if !status.is_success() {
            return Err(self.api_error("GET", &url, status, &body).into());
        }
        serde_json::from_str(&body).with_context(|| format!("could not parse games from GET {url}"))
    }

    /// The numeric game id for a game domain, cached for the process.
    pub fn game_id(&self, domain: &str) -> Result<u64> {
        crate::util::validate_game_domain(domain)?;
        if let Some(id) = self
            .game_ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(domain)
        {
            return Ok(*id);
        }
        let data: graphql::GameData = self.graphql(
            "game",
            graphql::GAME_QUERY,
            &serde_json::json!({ "domain": domain }),
        )?;
        let id = data
            .game
            .ok_or_else(|| Error::NotFound(format!("game `{domain}`")))?
            .id
            .max(0)
            .cast_unsigned();
        self.game_ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(domain.to_string(), id);
        Ok(id)
    }

    /// Mint a download URL from the website. Requires a session cookie
    /// (`NEXUSMODS_COOKIES`) but not premium membership.
    pub fn web_download_url(&self, file_id: u64, game_id: u64) -> Result<String> {
        let cookies = self.cookies.clone().ok_or(Error::MissingCookies {
            env: crate::config::COOKIES_ENV,
        })?;
        let body = format!("game_id={game_id}&fid={file_id}&collection_id=0");
        crate::vlog!("POST {WEB_DOWNLOAD_URL} (fid={file_id}, game_id={game_id})");
        let response = self
            .web_http
            .post(WEB_DOWNLOAD_URL)
            .header("User-Agent", BROWSER_USER_AGENT)
            .header("Cookie", cookies)
            .header("Origin", "https://www.nexusmods.com/")
            .header("Accept-Encoding", "gzip, deflate, br, zstd")
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("X-Requested-With", "XMLHttpRequest")
            .header("Sec-Fetch-Dest", "empty")
            .header("Sec-Fetch-Mode", "cors")
            .header("Sec-Fetch-Site", "same-origin")
            .header("Priority", "u=0")
            .body(body)
            .send()
            .with_context(|| format!("POST {WEB_DOWNLOAD_URL} failed"))?;
        let status = response.status();
        crate::vlog!("  -> HTTP {status}");
        let text = response.text().unwrap_or_default();
        if !status.is_success() {
            return Err(self
                .api_error("POST", WEB_DOWNLOAD_URL, status, &text)
                .into());
        }
        let value: serde_json::Value = serde_json::from_str(&text).with_context(|| {
            format!("could not parse the response from POST {WEB_DOWNLOAD_URL}")
        })?;
        value
            .get("url")
            .and_then(|value| value.as_str())
            .map(str::to_string)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "the website did not return a download url (is the session cookie still valid?)"
                )
            })
    }

    /// Resolve a download URL for a file, preferring the API and falling back to
    /// the website.
    ///
    /// The API download-link endpoint only serves premium members, so it is
    /// probed at most once per run: the first *auth* failure is remembered and
    /// every later file goes straight to the website endpoint instead of paying
    /// for a doomed API call each time. Other failures (a missing file, a
    /// network error) are per-file and are reported as-is.
    pub fn download_url(&self, game: &str, mod_id: u64, file_id: u64) -> Result<DownloadSource> {
        match self.api_downloads_available() {
            Some(false) => {
                return self.web_download_url_for(
                    game,
                    file_id,
                    "the API download links are unavailable",
                );
            }
            Some(true) => return self.api_download_url(game, mod_id, file_id),
            None => {}
        }
        // Serialize the first probe so concurrent downloads do not all hit the
        // API endpoint before its availability is known.
        let probe = self
            .api_probe
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match self.api_downloads_available() {
            Some(false) => {
                drop(probe);
                return self.web_download_url_for(
                    game,
                    file_id,
                    "the API download links are unavailable",
                );
            }
            Some(true) => {
                drop(probe);
                return self.api_download_url(game, mod_id, file_id);
            }
            None => {}
        }
        let result = self.download_links(game, mod_id, file_id);
        match &result {
            Ok(_) => self.set_api_downloads_available(true),
            Err(error) if is_auth_error(error) => self.set_api_downloads_available(false),
            Err(_) => {}
        }
        drop(probe);
        self.finish_download_url(game, file_id, result)
    }

    fn api_download_url(&self, game: &str, mod_id: u64, file_id: u64) -> Result<DownloadSource> {
        let result = self.download_links(game, mod_id, file_id);
        if let Err(error) = &result
            && is_auth_error(error)
        {
            self.set_api_downloads_available(false);
        }
        self.finish_download_url(game, file_id, result)
    }

    fn finish_download_url(
        &self,
        game: &str,
        file_id: u64,
        result: Result<Vec<DownloadLink>>,
    ) -> Result<DownloadSource> {
        match result {
            Ok(links) => match links.into_iter().next() {
                Some(link) => Ok(DownloadSource {
                    url: link.uri,
                    via_web: false,
                }),
                None => {
                    self.web_download_url_for(game, file_id, "the API returned no download link")
                }
            },
            Err(error) => {
                if is_auth_error(&error) {
                    self.web_download_url_for(game, file_id, &format!("{error}"))
                } else {
                    Err(error)
                }
            }
        }
    }

    /// Whether the API download-link endpoint is known to work (`Some(true)`),
    /// known to be unusable (`Some(false)`), or not yet tried (`None`).
    fn api_downloads_available(&self) -> Option<bool> {
        *self
            .api_downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set_api_downloads_available(&self, available: bool) {
        *self
            .api_downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(available);
    }

    fn web_download_url_for(
        &self,
        game: &str,
        file_id: u64,
        reason: &str,
    ) -> Result<DownloadSource> {
        crate::vlog!("API download link unavailable ({reason}); falling back to the website");
        let game_id = self.game_id(game)?;
        let url = self.web_download_url(file_id, game_id)?;
        Ok(DownloadSource { url, via_web: true })
    }

    /// Stream a URL to `dest`, reporting progress to `progress` when given.
    ///
    /// When `via_web` is set, the browser User-Agent is used and the session
    /// cookie is sent only to the exact `NexusMods` web origin, never to a CDN.
    pub fn download_to(
        &self,
        url: &str,
        dest: &Path,
        via_web: bool,
        progress: Option<&crate::progress::Downloads>,
    ) -> Result<()> {
        let parsed = parse_download_url(url, via_web)?;
        let display_url = redacted_download_url(&parsed);
        crate::vlog!("GET {display_url} -> {}", dest.display());
        let send_cookies = via_web && is_web_cookie_origin(&parsed);
        let client = if via_web {
            &self.web_http
        } else {
            &self.download_http
        };
        // Archives are already compressed, so ask for an identity transfer: it
        // avoids pointless re-compression and keeps Content-Length accurate so
        // the progress bar can show real bytes. If a server ignores this and
        // compresses anyway, reqwest transparently decompresses it.
        let mut request = client.get(parsed).header("Accept-Encoding", "identity");
        if via_web {
            request = request.header("User-Agent", BROWSER_USER_AGENT);
            if send_cookies && let Some(cookies) = &self.cookies {
                request = request.header("Cookie", cookies);
            }
        }
        let mut response = request
            .send()
            .map_err(reqwest::Error::without_url)
            .with_context(|| format!("download request to {display_url} failed"))?;
        if !response.status().is_success() {
            bail!("download failed with status {}", response.status());
        }

        let file_name = dest
            .file_name()
            .context("download destination has no filename")?;
        let label = file_name.to_string_lossy();
        let expected_len = response.content_length();
        let encoded = response
            .headers()
            .get(reqwest::header::CONTENT_ENCODING)
            .is_some_and(|value| value != "identity");
        let file_progress = progress.map(|progress| progress.start_file(&label, expected_len));

        let parent = dest
            .parent()
            .context("download destination has no parent")?;
        let parent = Dir::open_ambient_dir(parent, ambient_authority())
            .with_context(|| format!("failed to open download directory {}", parent.display()))?;
        let (tmp_name, mut file) = create_temp_file(&parent)?;
        let written = match write_body(&mut response, &mut file, file_progress.as_ref()) {
            Ok(written) => written,
            Err(error) => {
                drop(file);
                let _ = parent.remove_file(&tmp_name);
                return Err(error);
            }
        };
        drop(file);
        if !encoded
            && let Some(expected) = expected_len
            && written != expected
        {
            let _ = parent.remove_file(&tmp_name);
            bail!(
                "download of {display_url} was truncated: expected {expected} bytes, got {written}"
            );
        }
        if let Some(file_progress) = file_progress {
            file_progress.finish();
        }
        if let Err(error) = parent.rename(&tmp_name, &parent, file_name) {
            let _ = parent.remove_file(&tmp_name);
            return Err(error)
                .with_context(|| format!("failed to move {} into place", dest.display()));
        }
        Ok(())
    }
}

static DOWNLOAD_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn create_temp_file(parent: &Dir) -> Result<(String, cap_std::fs::File)> {
    for _ in 0..128 {
        let unique = DOWNLOAD_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!(".nmc-{}.{unique}.part", std::process::id());
        let mut options = cap_std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        match parent.open_with(&name, &options) {
            Ok(file) => return Ok((name, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    bail!("could not allocate a unique download temporary file")
}

/// Stream `response` into `file`, returning the number of bytes written.
#[allow(clippy::large_stack_arrays)]
fn write_body(
    response: &mut reqwest::blocking::Response,
    file: &mut cap_std::fs::File,
    progress: Option<&crate::progress::FileProgress<'_>>,
) -> Result<u64> {
    let mut buf = [0u8; 64 * 1024];
    let mut written = 0u64;
    loop {
        let n = response.read(&mut buf)?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut *file, &buf[..n])?;
        written += n as u64;
        if let Some(progress) = progress {
            progress.advance(n as u64);
        }
    }
    file.sync_all().ok();
    Ok(written)
}

/// Whether an API error means the API download links are unavailable to this
/// user (no premium), as opposed to a per-file problem.
fn is_auth_error(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<Error>(),
        Some(Error::PremiumRequired | Error::Api { status: 401, .. })
    )
}

/// Pull a human-readable message out of an API error body.
fn extract_message(body: &str, status: StatusCode) -> String {
    let trimmed = body.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
        for key in ["message", "detail", "error", "title"] {
            if let Some(text) = value.get(key).and_then(|value| value.as_str())
                && !text.is_empty()
            {
                return text.to_string();
            }
        }
    }
    if trimmed.is_empty() {
        status
            .canonical_reason()
            .unwrap_or("unknown error")
            .to_string()
    } else if trimmed.starts_with('<') {
        "the server returned an HTML page instead of JSON (a login or bot-check page?)".to_string()
    } else if trimmed.chars().count() > 200 {
        trimmed.chars().take(200).collect::<String>() + "…"
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_games_are_cached_for_offline_clients() {
        let dir = tempfile::tempdir().unwrap();
        let client = NexusClient::new(Some("key".into()), None)
            .unwrap()
            .with_cache(dir.path().to_path_buf(), Duration::from_secs(3600));
        let expected = vec![
            GameInfo {
                name: Some("Baldur's Gate 3".into()),
                domain_name: "baldursgate3".into(),
            },
            GameInfo {
                name: None,
                domain_name: "../invalid".into(),
            },
        ];
        let calls = std::cell::Cell::new(0);
        let first = client
            .games_with(|| {
                calls.set(calls.get() + 1);
                Ok(expected.clone())
            })
            .unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].domain_name, "baldursgate3");
        drop(client);

        let offline = NexusClient::new(None, None)
            .unwrap()
            .with_cache(dir.path().to_path_buf(), Duration::from_secs(3600));
        let second = offline
            .games_with(|| panic!("cached games should not fetch online"))
            .unwrap();
        assert_eq!(second.len(), first.len());
        assert_eq!(second[0].domain_name, first[0].domain_name);
        assert_eq!(second[0].name, first[0].name);
    }

    #[test]
    fn api_redirects_stay_on_the_same_origin() {
        let previous = Url::parse("https://api.nexusmods.com/v1/users").unwrap();
        assert!(
            validate_api_redirect(
                &Url::parse("https://api.nexusmods.com/v2/mods").unwrap(),
                &previous
            )
            .is_ok()
        );
        for next in [
            "https://example.com/mods",
            "https://www.nexusmods.com/mods",
            "https://api.nexusmods.com:444/mods",
            "http://api.nexusmods.com/mods",
        ] {
            assert!(
                validate_api_redirect(&Url::parse(next).unwrap(), &previous).is_err(),
                "{next}"
            );
        }
    }

    #[test]
    fn web_downloads_require_https_nexus_hosts() {
        assert!(parse_download_url("https://www.nexusmods.com/download", true).is_ok());
        assert!(parse_download_url("https://file-server.nexusmods.com/file", true).is_ok());
        assert!(parse_download_url("https://supporter-files.nexus-cdn.com/file", true).is_ok());
        assert!(parse_download_url("http://www.nexusmods.com/download", true).is_err());
        assert!(parse_download_url("https://example.com/file", true).is_err());
        assert!(parse_download_url("https://evilnexusmods.com/file", true).is_err());
        assert!(parse_download_url("https://evilnexus-cdn.com/file", true).is_err());
        assert!(parse_download_url("https://www.nexusmods.com:444/download", true).is_err());
        assert!(parse_download_url("https://user@www.nexusmods.com/download", true).is_err());
        assert!(parse_download_url("https://cdn.example.com/file", false).is_ok());
        assert!(parse_download_url("http://cdn.example.com/file", false).is_err());
    }

    #[test]
    fn download_url_diagnostics_redact_credentials() {
        let url = Url::parse(
            "https://supporter-files.nexus-cdn.com/file.zip?key=sensitive&expires=123#private",
        )
        .unwrap();
        assert_eq!(
            redacted_download_url(&url),
            "https://supporter-files.nexus-cdn.com/file.zip"
        );

        for result in [
            parse_download_url("https://user:sensitive@www.nexusmods.com/download", true),
            parse_download_url("http://www.nexusmods.com/download?key=sensitive", true),
            parse_download_url("https://www.nexusmods.com:444/download?key=sensitive", true),
        ] {
            let message = format!("{:#}", result.unwrap_err());
            assert!(!message.contains("sensitive"), "{message}");
        }
    }

    #[test]
    fn cookies_are_limited_to_the_exact_web_origin() {
        assert!(is_web_cookie_origin(
            &Url::parse("https://www.nexusmods.com/download").unwrap()
        ));
        for url in [
            "https://nexusmods.com/download",
            "https://file-server.nexusmods.com/file",
            "https://supporter-files.nexus-cdn.com/file",
            "https://www.nexusmods.com:444/download",
            "http://www.nexusmods.com/download",
            "https://user@www.nexusmods.com/download",
        ] {
            assert!(!is_web_cookie_origin(&Url::parse(url).unwrap()), "{url}");
        }
    }

    #[test]
    fn extracts_messages_from_error_bodies() {
        assert_eq!(
            extract_message(
                r#"{"message":"Please provide a valid API Key"}"#,
                StatusCode::UNAUTHORIZED
            ),
            "Please provide a valid API Key"
        );
        assert_eq!(
            extract_message(
                r#"{"status":404,"error":"Not Found"}"#,
                StatusCode::NOT_FOUND
            ),
            "Not Found"
        );
        assert_eq!(
            extract_message(
                r#"{"type":"about:blank","title":"Unauthorized","detail":"nope"}"#,
                StatusCode::UNAUTHORIZED
            ),
            "nope"
        );
        assert_eq!(extract_message("", StatusCode::NOT_FOUND), "Not Found");
        assert_eq!(
            extract_message("plain text", StatusCode::BAD_REQUEST),
            "plain text"
        );
        assert_eq!(
            extract_message("<!DOCTYPE html><html>…", StatusCode::FORBIDDEN),
            "the server returned an HTML page instead of JSON (a login or bot-check page?)"
        );
    }

    #[test]
    fn api_download_availability_is_remembered() {
        let client = NexusClient::new(None, None).unwrap();
        assert_eq!(client.api_downloads_available(), None);
        client.set_api_downloads_available(false);
        assert_eq!(client.api_downloads_available(), Some(false));
        client.set_api_downloads_available(true);
        assert_eq!(client.api_downloads_available(), Some(true));
    }

    #[test]
    fn only_auth_errors_are_recoverable() {
        let api = |status| Error::Api {
            method: "GET",
            url: "u".into(),
            status,
            message: "m".into(),
        };
        assert!(is_auth_error(&Error::PremiumRequired.into()));
        assert!(is_auth_error(&api(401).into()));
        assert!(!is_auth_error(&api(404).into()));
        assert!(!is_auth_error(&anyhow::anyhow!("network down")));
    }
}
