# Hitr

**Give your coding agent five minutes of API access without pasting a key into chat.**

Hitr is a local API client for Apple Silicon Macs. Save a request once, run it yourself or let an agent call it through MCP. Hitr attaches your credentials on your Mac. No Hitr account, cloud sync or telemetry.

[Download for macOS](https://github.com/thenicekat/hitr/releases/latest) · [Try the demo](examples/README.md) · [Connect an agent](docs/AGENT_ACCESS.md) · [Quick start](docs/QUICKSTART.md) · [Benchmarks](#openapi-import-benchmarks)

![Hitr in dark mode with a saved List orders request, its staging parameters and the 200 OK JSON response side by side.](docs/media/requests-side-by-side.png)

*Sample collection in the side-by-side layout. Press **⌘K** to find a request or **⌘F** to search the JSON response.*

## Try it without a key

1. Open Hitr’s floating icon and choose **APIs**. Paste `https://jsonplaceholder.typicode.com/posts/1` and press **⌘Enter** to send a public request.
2. To see an agent make the call, run the [Playground demo](examples/README.md). It starts a local MCP client and an isolated copy of Hitr. No AI subscription required.
3. Choose **Approval required** for **Playground** and grant five minutes of access. Allow the GET, then review the POST and choose **Allow once** or **Deny**.

<details>
<summary>Watch a GET and POST go through the approval flow</summary>

![Hitr shows an approved GET, asks before a POST, and records the decision in the floating activity panel.](docs/media/agent-activity.gif)

*Demo with sample data. Request approvals require Hitr 0.4.0 or later.*

</details>

## Decide when an agent can send

Environments start with no access. Choose one of two modes for each environment you enable.

| Mode | What happens when an agent calls a saved request |
| --- | --- |
| **Approval required** | Review every call, including GET and HEAD. A request expires unanswered after 60 seconds. |
| **Fully approved** | All methods run without prompts, including writes and deletes. |

Choose an expiry separately. For example, give an agent five minutes of **Fully approved** access for a batch of staging requests, or keep **Approval required** on a sensitive environment until revoked.

Open **Agent Access & Environments → Activity** or click the floating badge to review a request. Lock the vault to pause MCP. Revoking access can stop a pending call. It cannot undo a request the server has already received.

Grants apply to **all local MCP clients** and every saved request in the active collection that can use that environment. Responses may contain sensitive data. [Read about permissions and redaction](docs/AGENT_ACCESS.md) before connecting a private API.

### Connect plugins

Open [**Plugins**](docs/AGENT_ACCESS.md#plugins) to connect GitHub, Grafana, Slack and other hosted services. See [provider setup and permissions](docs/AGENT_ACCESS.md#provider-setup) for required accounts, OAuth registration and scopes. Connections and tool permissions are encrypted in the vault. Unlocking restores access for approved tools when MCP is on.

<details>
<summary>Browse the plugin catalog</summary>

![The Plugins tab groups services by category, with search, a category filter and a Manage tab for installed plugins.](docs/media/plugin-catalog.png)

</details>

## Work with APIs

- Paste cURL or import OpenAPI. Edit headers, query parameters, authentication and JSON or text bodies.
- Save requests as local YAML. Hitr preserves examples and comments and checks for changes from other editors.
- Keep supported credentials in an encrypted vault. Copy cURL with credentials redacted by default.
- Inspect the last 20 manual responses per saved request. Restore deleted requests and environments or export a backup.

<details>
<summary>See the import preview for GitHub’s REST API</summary>

![The OpenAPI dialog previews 1,307 requests in 46 folders and shows sample endpoints, the destination folder and an optional environment.](docs/media/openapi-preview.png)

</details>

## OpenAPI import benchmarks

Hitr imported and saved **5,000 requests in 1.36 seconds** on an Apple M3 Pro. Each time is the median of three runs using [Hitr at `9188d3b`](https://github.com/thenicekat/hitr/commit/9188d3bfa85679da01d7e4da37c2356f225f9398) or Bruno’s conversion and YAML libraries. Hitr’s times include the final disk sync introduced after v0.5.7.

| Operations and input | Hitr | Bruno |
| --- | ---: | ---: |
| 1,000 · JSON | 385 ms | 900 ms |
| 1,000 · YAML | 366 ms | 935 ms |
| 5,000 · JSON | 1,359 ms | 4,351 ms |
| 1,307 · GitHub JSON | 620 ms | 1,914 ms |

Every saved method and path matched the input. For 5,000 requests, Bruno wrote 10.77 MB of YAML including response examples. Hitr wrote 3.68 MB including typed inputs for MCP. Timings exclude desktop startup, rendering, preview and reload.

[Memory use and conversion benchmarks with Postman and legacy Insomnia](docs/benchmarks/openapi.md) · [Individual runs (CSV)](docs/benchmarks/openapi.csv)

## Keep a test checklist in Notes

Pin a checklist, record the order ID from a response and set a reminder to verify the refund. Open the same note in the floating panel while you work in another app. [See Notes shortcuts and workflows](docs/QUICKSTART.md#notes-tasks-and-reminders).

![The Notes sidebar shows pinned checklists. The selected checkout test includes completed tasks, two open tasks and the sample order ID.](docs/media/notes-workspace.png)

## Install

Open the [latest Apple Silicon DMG](https://github.com/thenicekat/hitr/releases/latest) and drag Hitr to Applications. Builds are ad hoc signed and may require macOS approval on first launch. Intel Macs, Linux and Windows have no release builds.

[Privacy and recovery](docs/PRIVACY.md) · [Release notes](CHANGELOG.md) · [Report a problem](https://github.com/thenicekat/hitr/issues/new/choose)

## Develop

Built with Rust, Tauri, and Dioxus. See [development](docs/DEVELOPMENT.md) and [architecture](ARCHITECTURE.md).

Hitr is source-available under [MIT with Commons Clause 1.0](LICENSE). Personal and internal business use, modification, and free redistribution are permitted. Selling Hitr, or a paid product or service whose value derives entirely or substantially from Hitr, is restricted by the Commons Clause. This is not an OSI open-source license.

Earlier MIT-licensed versions and third-party code retain their original permissions; see [third-party and legacy notices](THIRD_PARTY_NOTICES.md). The full license and notices are also included in the packaged app.
