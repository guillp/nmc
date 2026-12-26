//! `nmc config` — manage the global configuration.

use anyhow::{Context, Result, bail};

use crate::cli::{ConfigArgs, ConfigCommand};
use crate::commands::nexus_client;
use crate::config::{API_KEY_ENV, COOKIES_ENV, Config};
use crate::nexus::NexusClient;
use crate::util;

#[allow(clippy::too_many_lines)]
pub fn run(args: ConfigArgs) -> Result<()> {
    match args.command {
        ConfigCommand::SetKey { key, no_check } => {
            let key = read_secret(key, "NexusMods API key: ", "the API key is empty")?;
            let mut config = Config::load()?;

            let status = if no_check {
                "not verified".to_string()
            } else {
                // Validate before saving so a bad key is never written to the config.
                let client = NexusClient::new(Some(key.clone()), config.cookies())?;
                let user = client.validate().with_context(|| {
                    "the API key was rejected by api.nexusmods.com — check it in your account settings, \
                     or pass --no-check to save it anyway. The config was left unchanged"
                })?;
                format!(
                    "verified for user `{}`, premium: {}",
                    util::sanitize(user.name.as_deref().unwrap_or("unknown")),
                    if user.is_premium { "yes" } else { "no" }
                )
            };

            config.api_key = Some(key);
            config.save()?;
            util::print_success(&format!(
                "API key saved to {} ({status})",
                Config::path()?.display()
            ));
        }
        ConfigCommand::SetCookie { cookie, no_check } => {
            let cookie = read_secret(
                cookie,
                "NexusMods session cookie: ",
                "the cookie string is empty",
            )?;
            let mut config = Config::load()?;

            let verified = if no_check {
                false
            } else {
                // Verify before saving so a bad cookie is never written to the config.
                let client = NexusClient::new(config.api_key(), Some(cookie.clone()))?;
                match client.check_cookie() {
                    Ok(true) => true,
                    Ok(false) => bail!(
                        "the cookie was rejected — www.nexusmods.com did not sign the session in.\n\
                         Log in again and copy a fresh cookie, or pass --no-check to save it anyway.\n\
                         The config was left unchanged."
                    ),
                    Err(error) => {
                        return Err(error.context(
                            "could not verify the cookie (pass --no-check to save it anyway). The config was left unchanged",
                        ));
                    }
                }
            };

            config.cookies = Some(cookie);
            config.save()?;
            let status = if verified { "verified" } else { "not verified" };
            util::print_success(&format!(
                "Session cookie saved to {} ({status})",
                Config::path()?.display()
            ));
        }
        ConfigCommand::Show => {
            let config = Config::load()?;
            match config.api_key() {
                Some(key) => println!("API key: {}", util::mask_secret(&key)),
                None => print_api_key_not_set(),
            }
            match config.cookies() {
                Some(cookie) => println!(
                    "Session cookie: {} ({} bytes)",
                    util::mask_secret(&cookie),
                    cookie.len()
                ),
                None => print_cookie_not_set(),
            }
        }
        ConfigCommand::Check => {
            let config = Config::load()?;
            let has_key = config.api_key().is_some();
            let has_cookie = config.cookies().is_some();
            if !has_key && !has_cookie {
                print_api_key_not_set();
                print_cookie_not_set();
                return Ok(());
            }
            let client = nexus_client()?;
            if has_key {
                let user = client.validate()?;
                util::print_success(&format!(
                    "API key is valid for user `{}` (premium: {})",
                    util::sanitize(user.name.as_deref().unwrap_or("unknown")),
                    if user.is_premium { "yes" } else { "no" }
                ));
            } else {
                print_api_key_not_set();
            }
            if has_cookie {
                if client.check_cookie()? {
                    util::print_success("Session cookie is valid (signed in).");
                } else {
                    bail!(
                        "the session cookie was rejected — www.nexusmods.com did not sign the session in"
                    )
                }
            } else {
                print_cookie_not_set();
            }
        }
        ConfigCommand::Path => println!("{}", Config::path()?.display()),
    }
    Ok(())
}

fn print_api_key_not_set() {
    println!("API key: not set (set {API_KEY_ENV} or run `nmc config set-key <KEY>`)");
}

fn print_cookie_not_set() {
    println!("Session cookie: not set (set {COOKIES_ENV} or run `nmc config set-cookie <COOKIE>`)");
}

/// Take a secret from the argument, or read it from stdin when omitted so it
/// does not end up in shell history or the process list.
fn read_secret(value: Option<String>, prompt: &str, empty_message: &str) -> Result<String> {
    let raw = if let Some(value) = value {
        value
    } else {
        use std::io::IsTerminal;
        if std::io::stdin().is_terminal() {
            rpassword::prompt_password(prompt)?
        } else {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
            text
        }
    };
    let secret = raw.trim().to_string();
    if secret.is_empty() {
        bail!("{empty_message}");
    }
    Ok(secret)
}
