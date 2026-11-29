# Hitr

A private workspace for API requests, notes, tasks, and quiet reminders on your Mac. No account, cloud sync, or telemetry.

Hitr opens with its floating notes icon. Write a thought, turn a line into a task, or set a quiet reminder. Open **APIs** from the note header when you need to work with requests; **Notes** takes you back.

## Get started

Download the Apple Silicon DMG from [GitHub Releases](https://github.com/thenicekat/hitr/releases/latest), open it, and drag Hitr to Applications. Current builds support Apple Silicon Macs. Intel, Windows, and Linux releases are not currently provided.

Hitr uses the existing ad-hoc macOS build and may require macOS approval on first launch. Automatic updates continue through the existing release workflow. See [release instructions](docs/RELEASING.md).

- [Quick start](docs/QUICKSTART.md)
- [Privacy, storage, and recovery](docs/PRIVACY.md)
- [Report a problem or request a feature](https://github.com/thenicekat/hitr/issues/new/choose)
- [Release notes](CHANGELOG.md)

## APIs

Open APIs and paste a URL or cURL command into the address field. Send immediately; a public request needs no environment or credential password. Start with an untitled draft and save it when useful. Saved requests autosave after editing, while Send always uses the current editor values.

- HTTP methods, query parameters, headers, JSON/text bodies, and authentication
- cURL and OpenAPI import, with explicit errors for unsupported cURL options
- Local YAML collections that remain editable in other tools
- Preservation of examples, unknown fields, and unrelated formatting/comments
- Detection of files changed outside Hitr before saving
- Bearer, API key, and Basic authentication; supported literal credentials are stored in the encrypted vault when saved
- Last 20 responses per saved request, with environment, destination, and time
- Cancel requests, 30-second request timeout, and bounded text/binary response previews
- Copy an equivalent cURL command, redacted by default, or explicitly include credentials
- Recoverable request/environment deletion and collection/notebook backup export
- Optional [agent access through MCP](docs/AGENT_ACCESS.md), off by default

Choose a collection from its name in the sidebar. Recent folders and **Show in Finder** are available there. The environment selector sits beside the request details; no environment is required for a complete URL.

## Notes, tasks, and reminders

The floating icon remains the starting point. Click to write, or drag it wherever you work. Notes autosave and support formatting, multiple notes, checkboxes, task stacks, hiding completed tasks, and reminders on individual lines.

When a reminder is due, the whole floating icon glows. Clicking it returns to the relevant note and line. There are no sounds or notification popups. **Hitr must be running** to show the reminder; it does not register system alarms.

The note menu controls appearance, text size, stay-on-top behavior, the quick tour, and deletion. Undo restores the latest deleted note, including its reminders, and survives relaunch. API changes do not remove or reset notes, tasks, or reminders.

## Keyboard

| Shortcut | Action |
|---|---|
| ⌘N | Open the API draft |
| ⌘K | Find a request |
| ⌘Enter | Send the current request |
| ⌘S | Save the current API request immediately |
| Escape | Close a dialog |
| ↑ / ↓ on a request row | Move between requests |
| ⌘⇧L in notes | Toggle a task checkbox |

## Develop

Built with Rust, Tauri, and Dioxus. See [development](docs/DEVELOPMENT.md) and [architecture](ARCHITECTURE.md).

Hitr is source-available under [MIT with Commons Clause 1.0](LICENSE). Personal and internal business use, modification, and free redistribution are permitted. Selling Hitr, or a paid product or service whose value derives entirely or substantially from Hitr, is restricted by the Commons Clause. This is not an OSI open-source license.

Earlier MIT-licensed versions and third-party code retain their original permissions; see [third-party and legacy notices](THIRD_PARTY_NOTICES.md). The full license and notices are also included in the packaged app.
