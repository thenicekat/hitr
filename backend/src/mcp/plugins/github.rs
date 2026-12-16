//! GitHub App device authorization or an explicit import from gh.
//! The device flow only needs the provider's public app ID.
use super::{
    oauth::{Credentials, Tokens},
    SignIn,
};
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use std::{path::Path, process::Stdio, sync::Mutex, time::Duration};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

pub(super) const READ_ONLY: &str = "https://api.githubcopilot.com/mcp/x/all/readonly";
pub(super) const ALL: &str = "https://api.githubcopilot.com/mcp/x/all";
const DEVICE: &str = "https://github.com/login/device";
const ERROR: &str = "GitHub sign-in failed. Check your connection and GitHub App permissions.";
const CLI_ERROR: &str = "Sign in to github.com with gh auth login, then try again.";
const TIMEOUT: &str = "This code expired. Start GitHub sign-in again.";

fn app_id() -> Option<String> {
    option_env!("HITR_GITHUB_CLIENT_ID")
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| std::env::var("HITR_GITHUB_CLIENT_ID").ok())
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
        })
}

pub(super) fn browser_available() -> bool {
    app_id().is_some()
}

// Do not search the working directory or invoke an interactive shell.
pub(super) fn cli_path() -> Option<&'static str> {
    [
        "/opt/homebrew/bin/gh",
        "/usr/local/bin/gh",
        "/usr/bin/gh",
        "/opt/local/bin/gh",
    ]
    .into_iter()
    .find(|path| Path::new(path).is_file())
}

fn command() -> Result<Command, &'static str> {
    let mut cmd = Command::new(cli_path().ok_or(CLI_ERROR)?);
    cmd.env_clear()
        .env("HOME", std::env::var_os("HOME").ok_or(CLI_ERROR)?)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("PATH", "/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    Ok(cmd)
}

fn valid_login(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(crate) async fn accounts() -> Result<Vec<String>, &'static str> {
    let mut cmd = command()?;
    cmd.args([
        "auth",
        "status",
        "--hostname",
        "github.com",
        "--json",
        "hosts",
        "--jq",
        r#".hosts["github.com"][] | select(.state=="success") | .login"#,
    ]);
    let result = timeout(Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| CLI_ERROR)?
        .map_err(|_| CLI_ERROR)?;
    let names: Vec<_> = std::str::from_utf8(&result.stdout)
        .map_err(|_| CLI_ERROR)?
        .lines()
        .filter(|s| valid_login(s))
        .map(str::to_owned)
        .collect();
    if !result.status.success() || names.is_empty() {
        return Err(CLI_ERROR);
    }
    Ok(names)
}

pub(super) async fn cli(login: &str) -> Result<Tokens, &'static str> {
    if !valid_login(login) {
        return Err(CLI_ERROR);
    }
    let mut cmd = command()?;
    cmd.args(["auth", "token", "--hostname", "github.com", "--user", login]);
    let result = timeout(Duration::from_secs(12), cmd.output())
        .await
        .map_err(|_| CLI_ERROR)?
        .map_err(|_| CLI_ERROR)?;
    let bytes = zeroize::Zeroizing::new(result.stdout);
    if !result.status.success() {
        return Err(CLI_ERROR);
    }
    let token = std::str::from_utf8(&bytes).map_err(|_| CLI_ERROR)?.trim();
    Tokens::new(token, None).map_err(|_| CLI_ERROR)
}

pub(super) async fn login(
    method: SignIn,
    app: &AppHandle,
    http: &Client,
    display: &Mutex<Option<String>>,
    account: Option<String>,
    token: Option<SecretString>,
) -> Result<(Credentials, String), &'static str> {
    let mut tokens: Credentials = match method {
        SignIn::Cli => cli(account.as_deref().ok_or(CLI_ERROR)?).await?.into(),
        SignIn::Token => {
            Tokens::new(token.as_ref().ok_or(ERROR)?.expose_secret().trim(), None)?.into()
        }
        SignIn::Browser => device(app, http, display).await?,
    };
    let response = http
        .get("https://api.github.com/user")
        .bearer_auth(tokens.current(http).await?.expose_secret())
        .send()
        .await
        .map_err(|_| ERROR)?;
    let data = super::oauth::json_response(
        response,
        "GitHub couldn’t verify this account. Check the credential and try again.",
    )
    .await?;
    let name = data["login"]
        .as_str()
        .filter(|v| valid_login(v))
        .ok_or(ERROR)?;
    if method == SignIn::Cli && account.as_deref() != Some(name) {
        return Err("GitHub account changed. Select it again.");
    }
    Ok((tokens, name.to_owned()))
}

async fn device(
    app: &AppHandle,
    http: &Client,
    display: &Mutex<Option<String>>,
) -> Result<Credentials, &'static str> {
    let id =
        app_id().ok_or("This build needs a GitHub App registration. Use GitHub CLI instead.")?;
    let mut data = post(
        http,
        "https://github.com/login/device/code",
        &[("client_id", id.as_str())],
    )
    .await?;
    let code = data["user_code"]
        .as_str()
        .filter(|s| {
            s.len() <= 32
                && !s.is_empty()
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        .ok_or(ERROR)?
        .to_owned();
    let device = match data["device_code"].take() {
        Value::String(s) if !s.is_empty() => SecretString::from(s),
        _ => return Err(ERROR),
    };
    let ttl = data["expires_in"].as_u64().unwrap_or(900).min(900);
    let mut interval = data["interval"].as_u64().unwrap_or(5).max(5);
    *display.lock().unwrap() = Some(code);
    app.opener()
        .open_url(DEVICE, None::<&str>)
        .map_err(|_| "Couldn’t open your browser.")?;
    let result = timeout(Duration::from_secs(ttl), async {
        loop {
            sleep(Duration::from_secs(interval.min(900))).await;
            let body = post(
                http,
                "https://github.com/login/oauth/access_token",
                &[
                    ("client_id", id.as_str()),
                    ("device_code", device.expose_secret()),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ],
            )
            .await?;
            match body["error"].as_str() {
                Some("authorization_pending") => continue,
                Some("slow_down") => interval = interval.saturating_add(5),
                Some("access_denied") => return Err("GitHub authorization declined."),
                Some("expired_token") => return Err(TIMEOUT),
                Some(_) => return Err(ERROR),
                None => {
                    if !body["token_type"]
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("bearer"))
                    {
                        return Err(ERROR);
                    }
                    return Credentials::oauth(
                        body,
                        id,
                        "https://github.com/login/oauth/access_token".into(),
                    );
                }
            }
        }
    })
    .await
    .map_err(|_| TIMEOUT)?;
    if let Some(window) = app
        .get_webview_window("main")
        .filter(|w| w.is_visible().unwrap_or(false))
    {
        let _ = window.set_focus();
    }
    result
}

async fn post(http: &Client, url: &str, fields: &[(&str, &str)]) -> Result<Value, &'static str> {
    let response = http
        .post(url)
        .header("Accept", "application/json")
        .form(fields)
        .send()
        .await
        .map_err(|_| ERROR)?;
    super::oauth::json_response(response, ERROR).await
}
