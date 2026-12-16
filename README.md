# Hitr

**Give your coding agent five minutes of API access without pasting a key into chat.**

Hitr is a local API client for Apple Silicon Macs. Save a request once, run it yourself or let an agent call it through MCP. Hitr attaches your credentials on your Mac. No Hitr account, cloud sync or telemetry.

[Download for macOS](https://github.com/thenicekat/hitr/releases/latest) · [Try the demo](examples/README.md) · [Connect an agent](docs/AGENT_ACCESS.md) · [Quick start](docs/QUICKSTART.md)

![Hitr shows an approved GET, asks before a POST, and records the decision in the floating activity panel.](docs/media/agent-activity.gif)

*Demo with sample data. Request approvals require Hitr 0.4.0 or later.*

## Try it without a key

1. Open Hitr’s floating icon and choose **APIs**. Paste `https://jsonplaceholder.typicode.com/posts/1` and press **⌘Enter** to send a public request.
2. To see an agent make the call, run the [Playground demo](examples/README.md). It starts a local MCP client and an isolated copy of Hitr. No AI subscription required.
3. Choose **Approval required** for **Playground** and grant five minutes of access. Allow the GET, then review the POST and choose **Allow once** or **Deny**.

Open [**Plugins**](docs/AGENT_ACCESS.md#plugins) to connect GitHub, Grafana, Slack and other hosted services. See [provider setup and permissions](docs/AGENT_ACCESS.md#provider-setup) for required accounts, OAuth registration and scopes. Connections and tool permissions are encrypted in the vault. Unlocking restores access for approved tools when MCP is on.

## Decide when an agent can send

Environments start with no access. Choose one of two modes for each environment you enable.

| Mode | What happens when an agent calls a saved request |
| --- | --- |
| **Approval required** | Review every call, including GET and HEAD. A request expires unanswered after 60 seconds. |
| **Fully approved** | All methods run without prompts, including writes and deletes. |

Choose an expiry separately. For example, give an agent five minutes of **Fully approved** access for a batch of staging requests, or keep **Approval required** on a sensitive environment until revoked.

Open **Agent Access & Environments → Activity** or click the floating badge to review a request. Lock the vault to pause MCP. Revoking access can stop a pending call. It cannot undo a request the server has already received.

Grants apply to **all local MCP clients** and every saved request in the active collection that can use that environment. Responses may contain sensitive data. [Read about permissions and redaction](docs/AGENT_ACCESS.md) before connecting a private API.

## Work with APIs

- Paste cURL or import OpenAPI. Edit headers, query parameters, authentication and JSON or text bodies.
- Save requests as local YAML. Hitr preserves examples and comments and checks for changes from other editors.
- Keep supported credentials in an encrypted vault. Copy cURL with credentials redacted by default.
- Inspect the last 20 manual responses per saved request. Restore deleted requests and environments or export a backup.
- Keep notes, tasks and reminders in the **Notes** tab or the floating panel. [See the shortcuts and workflow](docs/QUICKSTART.md).

## Install

Open the [latest Apple Silicon DMG](https://github.com/thenicekat/hitr/releases/latest) and drag Hitr to Applications. Builds are ad hoc signed and may require macOS approval on first launch. Intel Macs, Linux and Windows have no release builds.

[Privacy and recovery](docs/PRIVACY.md) · [Release notes](CHANGELOG.md) · [Report a problem](https://github.com/thenicekat/hitr/issues/new/choose)

## Develop

Built with Rust, Tauri, and Dioxus. See [development](docs/DEVELOPMENT.md) and [architecture](ARCHITECTURE.md).

Hitr is source-available under [MIT with Commons Clause 1.0](LICENSE). Personal and internal business use, modification, and free redistribution are permitted. Selling Hitr, or a paid product or service whose value derives entirely or substantially from Hitr, is restricted by the Commons Clause. This is not an OSI open-source license.

Earlier MIT-licensed versions and third-party code retain their original permissions; see [third-party and legacy notices](THIRD_PARTY_NOTICES.md). The full license and notices are also included in the packaged app.
