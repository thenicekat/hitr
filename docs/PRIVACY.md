# Privacy, storage, and recovery

Hitr has no account, cloud sync, or telemetry. Requests go to the addresses you configure. Installed macOS builds check GitHub Releases for updates at launch and every 24 hours. Optional MCP clients can access saved requests only after you enable agent access, allow environments, and unlock credentials.

## Local AI provider

The AI provider is off by default. Hitr saves the selected CLI and optional model IDs in unencrypted `config.json`. Sign-in stays with the CLI. Hitr checks sign-in and requests model names and IDs from the local CLI. The CLI may refresh its list online. These checks send no prompt or workspace data. **Test connection** sends a fixed prompt through the selected CLI, which may use a remote model and consume account usage. Codex can include global instructions from its own profile. Hitr does not save the response. This test works independently of the vault and MCP.

[Suggested notes](AGENT_ACCESS.md#find-suggested-notes) run only when you request them with the vault unlocked and MCP enabled. HITR sends your prompt, selected read tool names and schemas, the Slack user ID when available for a selected Slack account, and excerpts of tool results to the chosen CLI. Its provider may process the data remotely. Each read contributes up to 6,400 bytes of excerpts. Follow-up prompts can repeat previous excerpts. The model can use results to request further reads from the selected services. Select only services whose information you want used together. HITR excludes saved requests and tools that can make changes.

HITR keeps drafts in memory. Accepted notes and their source references are saved in the ordinary unencrypted notebook and included in exports. HITR never posts a draft back to a plugin.

## Agent activity

Hitr keeps active MCP calls and up to 20 finished calls in memory for the app session. Activity includes the saved name, environment, method, start time and outcome, plus HTTP status and latency when available. Calls in both approval modes appear. Timed grants live in memory. Hitr stores ongoing grants by environment file path and mode in `mcp-allowed-environments.json`. Pending reviews can also show a destination and a redacted body preview. Hitr removes the preview from the feed when the review ends. It does not save the feed to response history. Locking the vault pauses MCP and leaves existing activity metadata visible.

## What is encrypted

The local age-encrypted vault stores secret environment variables and supported literal request credentials saved through Hitr: Bearer/API-key/Basic passwords and recognized sensitive headers or query fields. Collection files store references to those saved values. Known request credentials are redacted from persisted response history. Redaction cannot identify all sensitive API data.

Request bodies, nonsecret variables, arbitrary custom fields, notes, and response history are not encrypted. Legacy collections may already contain literal credentials. Opening a collection does not migrate or rewrite its files; saving an authenticated request through the editor protects recognized credentials. Inspect files before sharing or committing them. A masked input is not a guarantee that every field or legacy file is encrypted.

Credentials lock after 15 minutes without activity. Locking blocks secret access and MCP; it does not hide public requests or erase response content already displayed in the app. A forgotten vault password cannot be recovered. Keep an independent secure copy of your credentials.

## Files

Requests and environments are YAML in your chosen collection. New installations choose a local collection automatically. Existing configured collections remain in their original location.

On macOS, notes (`notes.json`), note preferences, collection preferences (`config.json`), and the encrypted vault (`vault.age`) live under `~/Library/Application Support/hitr/`. Response history is in the collection's `.hitr/history/`; it retains at most 20 responses per request. Settings can disable recording, and the History menu can clear a request's history. Disabling recording does not delete existing history.

Hitr preserves unedited YAML content and refuses to overwrite a file when its recorded revision differs from the current file. Reload after external edits, or copy your draft before reloading. Supported saves use atomic replacement.

## Delete and restore

Deleted request and environment files move to the collection's `.hitr/trash/`. Restore the latest deletion from Settings. Hitr refuses to restore over an existing file. Environment secrets remain encrypted in the vault so the restored environment can use them. This recovery area is retained until you remove it yourself.

Deleted notes use the existing persistent notebook Undo. It retains the most recently deleted note until another deletion or dismissal; it is not a full notebook backup.

## Backup

**Settings → Export collection and notes** creates a ZIP containing the collection files and a copy of `notes.json`. It excludes credential values in the vault, response history, and deleted files. Legacy collection files and notes can still contain sensitive data; protect the archive.

To restore requests, extract the ZIP and open its `collection` folder in Hitr. On a new Mac, re-enter credentials. To restore the notebook, quit Hitr, make a separate copy of the current `notes.json`, then replace it with the archived `notes.json` in Hitr's application storage and reopen Hitr. Notebook replacement is a whole-notebook restore; keep the current copy to avoid losing newer work.

For a full manual backup, quit Hitr and securely copy the chosen collection and Hitr application storage directory. The encrypted vault requires its original password.
