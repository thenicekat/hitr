//! Outbound CLI calls are separate from inbound MCP permissions. Never accept
//! executable paths, arguments, prompts or environment variables over IPC.
use crate::{agent_types::*, workspace};
use directories::BaseDirs;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

const OUTPUT_LIMIT: usize = 16 * 1024;
const CHECK_ERROR: &str = "Couldn’t check sign-in. Update the CLI and try again.";
const TEST_ERROR: &str =
    "Connection test failed. Check the CLI version, sign-in, model and usage limits.";
const PROMPT: &str = "Reply with exactly HITR_OK and nothing else. Do not use tools.";

#[tauri::command]
pub fn agent_settings() -> Result<AgentSettings, String> {
    Ok(workspace::read()?.agent)
}

#[tauri::command]
pub fn save_agent_settings(mut settings: AgentSettings) -> Result<(), String> {
    for agent in [AgentCli::Codex, AgentCli::Claude] {
        let model = settings.model_mut(agent);
        *model = model.trim().to_owned();
        validate_model(model)?;
    }
    workspace::update(|prefs| prefs.agent = settings)
}

fn validate_model(model: &str) -> Result<(), &'static str> {
    if model.len() > 128
        || model.starts_with('-')
        || !model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-:/[]".contains(&c))
    {
        return Err("Enter a valid model ID or choose Default model.");
    }
    Ok(())
}

// Finder launches with a minimal PATH. Use known installation directories,
// never a collection, the current directory, or a shell startup script.
fn installation(home: &Path, agent: AgentCli) -> Option<PathBuf> {
    let binary = match agent {
        AgentCli::Codex => "codex",
        AgentCli::Claude => "claude",
    };
    let mut dirs = vec![
        home.join(".local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".npm-global/bin"),
        home.join(".volta/bin"),
    ];
    let nvm = home.join(".nvm");
    if let Ok(version) = std::fs::read_to_string(nvm.join("alias/default")) {
        let version = version.trim().trim_start_matches('v');
        if !version.is_empty() && version.split('.').all(|n| n.parse::<u32>().is_ok()) {
            dirs.push(nvm.join(format!("versions/node/v{version}/bin")));
        }
    }
    dirs.into_iter()
        .map(|dir| dir.join(binary))
        .find(|p| p.is_file())
}

fn command(path: &Path, home: &Path, cwd: &Path) -> Result<Command, &'static str> {
    let bin = path.parent().ok_or(CHECK_ERROR)?;
    let search = std::env::join_paths([
        bin,
        Path::new("/usr/bin"),
        Path::new("/bin"),
        Path::new("/opt/homebrew/bin"),
        Path::new("/usr/local/bin"),
    ])
    .map_err(|_| CHECK_ERROR)?;
    let mut cmd = Command::new(path);
    cmd.env_clear()
        .env("HOME", home)
        .env("PATH", search)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    Ok(cmd)
}

// Keep raw CLI output (including account identifiers) inside the host.
async fn run(
    cmd: Command,
    input: Option<&str>,
    seconds: u64,
    error: &'static str,
) -> Result<(bool, Vec<u8>), &'static str> {
    run_limited(cmd, input, seconds, error, OUTPUT_LIMIT).await
}

async fn run_limited(
    mut cmd: Command,
    input: Option<&str>,
    seconds: u64,
    error: &'static str,
    limit: usize,
) -> Result<(bool, Vec<u8>), &'static str> {
    timeout(Duration::from_secs(seconds), async {
        if input.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut child = cmd.spawn().map_err(|_| error)?;
        if let Some(input) = input {
            let mut stdin = child.stdin.take().ok_or(error)?;
            stdin.write_all(input.as_bytes()).await.map_err(|_| error)?;
        }
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .ok_or(error)?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| error)?;
        if bytes.len() > limit {
            return Err(error);
        }
        let status = child.wait().await.map_err(|_| error)?;
        match status.code() {
            Some(0) => Ok((true, bytes)),
            Some(1) => Ok((false, bytes)),
            _ => Err(error),
        }
    })
    .await
    .map_err(|_| "The CLI timed out. Try again.")?
}

#[tauri::command]
pub async fn agent_status(agent: AgentCli) -> Result<AgentStatus, &'static str> {
    let dirs = BaseDirs::new().ok_or(CHECK_ERROR)?;
    let home = dirs.home_dir();
    let Some(path) = installation(home, agent) else {
        return Ok(AgentStatus::Missing);
    };
    let dir = tempfile::tempdir().map_err(|_| CHECK_ERROR)?;
    status(agent, command(&path, home, dir.path())?).await
}

async fn status(agent: AgentCli, mut cmd: Command) -> Result<AgentStatus, &'static str> {
    let logged_in = match agent {
        AgentCli::Codex => {
            cmd.args(["login", "status"]);
            run(cmd, None, 10, CHECK_ERROR).await?.0
        }
        AgentCli::Claude => {
            cmd.args(["--safe-mode", "auth", "status", "--json"]);
            let (success, bytes) = run(cmd, None, 10, CHECK_ERROR).await?;
            serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|json| json["loggedIn"].as_bool())
                .filter(|logged_in| *logged_in == success)
                .ok_or(CHECK_ERROR)?
        }
    };
    Ok(if logged_in {
        AgentStatus::SignedIn
    } else {
        AgentStatus::SignedOut
    })
}

const MODEL_ERROR: &str = "Couldn’t load models. Refresh sign-in to try again.";
const INITIALIZE: &str = concat!(
    r#"{"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}"#,
    "\n"
);

#[tauri::command]
pub async fn agent_models(agent: AgentCli) -> Result<Vec<AgentModel>, &'static str> {
    let (_dir, mut cmd) = local_command(agent)?;
    let input = match agent {
        AgentCli::Codex => {
            cmd.args(["debug", "models"]);
            None
        }
        AgentCli::Claude => {
            // Only initialize the CLI protocol. Never submit a user turn.
            cmd.args([
                "--safe-mode",
                "--strict-mcp-config",
                "--tools",
                "",
                "--no-session-persistence",
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
            ]);
            Some(INITIALIZE)
        }
    };
    // Codex includes large instruction templates alongside the model metadata.
    let (ok, bytes) = run_limited(cmd, input, 12, MODEL_ERROR, 4 * 1024 * 1024).await?;
    if !ok {
        return Err(MODEL_ERROR);
    }
    model_list(agent, &bytes)
}

fn model_list(agent: AgentCli, bytes: &[u8]) -> Result<Vec<AgentModel>, &'static str> {
    use serde_json::Value;
    let (catalog, id_key, name_key) = match agent {
        AgentCli::Codex => (
            serde_json::from_slice::<Value>(bytes).map_err(|_| MODEL_ERROR)?,
            "slug",
            "display_name",
        ),
        AgentCli::Claude => {
            let mut message = bytes
                .split(|b| *b == b'\n')
                .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
                .find(|msg| {
                    msg["type"] == "control_response"
                        && msg["response"]["request_id"] == "models"
                        && msg["response"]["subtype"] == "success"
                })
                .ok_or(MODEL_ERROR)?;
            (
                message["response"]["response"].take(),
                "value",
                "displayName",
            )
        }
    };
    let mut models = Vec::<AgentModel>::new();
    for entry in catalog["models"].as_array().ok_or(MODEL_ERROR)? {
        if agent == AgentCli::Codex && entry["visibility"] != "list" {
            continue;
        }
        let Some(id) = entry[id_key].as_str() else {
            continue;
        };
        if id.is_empty()
            || id == "default"
            || validate_model(id).is_err()
            || models.iter().any(|m| m.id == id)
        {
            continue;
        }
        let name = entry[name_key]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 128 && !s.contains(char::is_control))
            .unwrap_or(id);
        models.push(AgentModel {
            id: id.to_owned(),
            name: name.to_owned(),
        });
        if models.len() == 128 {
            break;
        }
    }
    if models.is_empty() {
        Err(MODEL_ERROR)
    } else {
        Ok(models)
    }
}

#[tauri::command]
pub async fn test_agent() -> Result<(), String> {
    let settings = agent_settings()?;
    let agent = settings.selected.ok_or("Select an AI provider first.")?;
    let (_dir, cmd) = local_command(agent)?;
    test_connection(agent, settings.model(agent), cmd)
        .await
        .map_err(String::from)
}

fn local_command(agent: AgentCli) -> Result<(tempfile::TempDir, Command), &'static str> {
    let dirs = BaseDirs::new().ok_or(CHECK_ERROR)?;
    let home = dirs.home_dir();
    let path = installation(home, agent).ok_or("CLI not found. Check the installation.")?;
    let dir = tempfile::tempdir().map_err(|_| TEST_ERROR)?;
    let cmd = command(&path, home, dir.path())?;
    Ok((dir, cmd))
}

#[cfg(unix)]
pub(crate) async fn infer(settings: &AgentSettings, prompt: &str) -> Result<Vec<u8>, String> {
    if settings != &agent_settings()? {
        return Err("AI provider changed. Reopen suggestions and try again.".into());
    }
    let agent = settings
        .selected
        .ok_or("Select an AI provider in Agent Access.")?;
    let (_dir, cmd) = local_command(agent)?;
    let cmd = inference_command(agent, settings.model(agent), cmd)?;
    let error = "Couldn’t generate suggestions. Check your provider in Agent Access.";
    let (success, bytes) = run(cmd, Some(prompt), 90, error).await?;
    if !success {
        return Err(error.into());
    }
    Ok(bytes)
}

fn inference_command(
    agent: AgentCli,
    model: &str,
    mut cmd: Command,
) -> Result<Command, &'static str> {
    validate_model(model)?;
    match agent {
        AgentCli::Codex => {
            cmd.args([
                "exec",
                "--ignore-user-config",
                "--skip-git-repo-check",
                "--ephemeral",
                "--sandbox",
                "read-only",
                "--disable",
                "shell_tool",
                "--disable",
                "hooks",
                "--disable",
                "plugins",
                "--disable",
                "apps",
            ]);
        }
        AgentCli::Claude => {
            cmd.args([
                "--safe-mode",
                "--strict-mcp-config",
                "--tools",
                "",
                "--no-session-persistence",
                "--output-format",
                "text",
                "-p",
            ]);
        }
    }
    if !model.is_empty() {
        cmd.args(["--model", model]);
    }
    Ok(cmd)
}

async fn test_connection(agent: AgentCli, model: &str, cmd: Command) -> Result<(), &'static str> {
    let mut cmd = inference_command(agent, model, cmd)?;
    cmd.arg(PROMPT);
    let (success, bytes) = run(cmd, None, 60, TEST_ERROR).await?;
    if success && std::str::from_utf8(&bytes).is_ok_and(|s| s.trim() == "HITR_OK") {
        Ok(())
    } else {
        Err(TEST_ERROR)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn fixture(dir: &Path, script: &str) -> Command {
        let path = dir.join("test-cli");
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        command(&path, dir, dir).unwrap()
    }

    #[test]
    fn catalogs_only_expose_visible_valid_models() {
        let codex = br#"{"models":[
            {"visibility":"list","slug":"gpt-test","display_name":"GPT Test","instructions":"private"},
            {"visibility":"hide","slug":"secret"},
            {"visibility":"list","slug":"--flag"},
            {"visibility":"list","slug":"gpt-test"}
        ]}"#;
        assert_eq!(
            model_list(AgentCli::Codex, codex).unwrap(),
            [AgentModel {
                id: "gpt-test".into(),
                name: "GPT Test".into()
            }]
        );
        let claude = br#"{"type":"system","models":[{"value":"other"}]}
{"type":"control_response","response":{"subtype":"success","request_id":"models","response":{"models":[{"value":"default"},{"value":"opus[1m]","displayName":"Opus"}]}}}"#;
        assert_eq!(
            model_list(AgentCli::Claude, claude).unwrap(),
            [AgentModel {
                id: "opus[1m]".into(),
                name: "Opus".into()
            }]
        );
        assert_eq!(model_list(AgentCli::Claude, b"private"), Err(MODEL_ERROR));
        assert_eq!(
            model_list(AgentCli::Codex, br#"{"models":[]}"#),
            Err(MODEL_ERROR)
        );
    }

    #[tokio::test]
    #[ignore = "Checks installed CLI catalogs without sending prompts"]
    async fn installed_model_lists() {
        for agent in [AgentCli::Codex, AgentCli::Claude] {
            let models = agent_models(agent).await.unwrap();
            println!("{agent:?} returned {} models", models.len());
        }
    }

    #[test]
    fn preferences_default_to_off_and_preserve_models() {
        let mut prefs: workspace::Preferences = serde_json::from_str(r#"{"root":"old"}"#).unwrap();
        assert_eq!(prefs.agent, AgentSettings::default());
        prefs.agent.selected = Some(AgentCli::Claude);
        prefs.agent.claude_model = "sonnet".into();
        prefs.agent.codex_model = "gpt-5".into();
        let json = serde_json::to_string(&prefs).unwrap();
        let read: workspace::Preferences = serde_json::from_str(&json).unwrap();
        assert_eq!(read.root, "old");
        assert_eq!(read.agent, prefs.agent);
    }

    #[test]
    fn finds_local_installation_without_shell_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".local/bin/codex");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "").unwrap();
        assert_eq!(installation(dir.path(), AgentCli::Codex), Some(path));
    }

    #[tokio::test]
    async fn checks_login_without_forwarding_output() {
        let dir = tempfile::tempdir().unwrap();
        for (agent, script, expected) in [
            (
                AgentCli::Codex,
                r#"[ "$*" = "login status" ]"#,
                Ok(AgentStatus::SignedIn),
            ),
            (AgentCli::Codex, "exit 1", Ok(AgentStatus::SignedOut)),
            (
                AgentCli::Claude,
                r#"[ "$*" = "--safe-mode auth status --json" ] && echo '{"loggedIn":true}'"#,
                Ok(AgentStatus::SignedIn),
            ),
            (
                AgentCli::Claude,
                r#"echo '{"loggedIn":false}'; exit 1"#,
                Ok(AgentStatus::SignedOut),
            ),
            (AgentCli::Claude, "echo private", Err(CHECK_ERROR)),
            (
                AgentCli::Claude,
                "echo private >&2; exit 2",
                Err(CHECK_ERROR),
            ),
        ] {
            assert_eq!(status(agent, fixture(dir.path(), script)).await, expected);
        }
    }

    #[tokio::test]
    async fn passes_evidence_only_over_stdin() {
        let dir = tempfile::tempdir().unwrap();
        for agent in [AgentCli::Codex, AgentCli::Claude] {
            let cmd = fixture(dir.path(), r#"echo "$@" > args; cat"#);
            let cmd = inference_command(agent, "", cmd).unwrap();
            let data = "untrusted message $HOME";
            let (ok, bytes) = run(cmd, Some(data), 5, TEST_ERROR).await.unwrap();
            assert!(ok);
            assert_eq!(bytes, data.as_bytes());
            assert!(!fs::read_to_string(dir.path().join("args"))
                .unwrap()
                .contains(data));
        }
    }

    #[tokio::test]
    async fn tests_only_the_fixed_prompt_with_restricted_options() {
        let dir = tempfile::tempdir().unwrap();
        for (agent, model) in [(AgentCli::Claude, "sonnet"), (AgentCli::Codex, "")] {
            let cmd = fixture(dir.path(), r#"printf '%s\n' "$@" > args; echo HITR_OK"#);
            test_connection(agent, model, cmd).await.unwrap();
            let args = fs::read_to_string(dir.path().join("args")).unwrap();
            assert_eq!(args.lines().last(), Some(PROMPT));
            if agent == AgentCli::Claude {
                assert!(args.contains("--safe-mode\n--strict-mcp-config\n--tools\n\n"));
                assert!(args.contains("--model\nsonnet\n"));
            } else {
                assert!(args.starts_with("exec\n--ignore-user-config\n"));
                assert!(args.contains("--sandbox\nread-only\n"));
                assert!(!args.contains("--model"));
            }
        }
    }

    #[tokio::test]
    async fn rejects_flags_unexpected_responses_and_failed_processes() {
        let dir = tempfile::tempdir().unwrap();
        for model in ["--help", "bad id", "$HOME", &"x".repeat(129)] {
            assert!(validate_model(model).is_err());
        }
        for script in [
            "echo private",
            "echo HITR_OK; exit 1",
            "head -c 20000 /dev/zero",
        ] {
            let cmd = fixture(dir.path(), script);
            assert_eq!(
                test_connection(AgentCli::Codex, "", cmd).await,
                Err(TEST_ERROR)
            );
        }
    }
}
