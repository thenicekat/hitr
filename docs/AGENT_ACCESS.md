# Agent access

The activity panel and approvals require Hitr 0.4.0 or later. **v0.3.7 sends all allowed requests immediately**, including temporary writes.

## Use a local AI provider

Open **Agent Access & Environments → AI provider**. Choose **Codex** or **Claude Code** to check the CLI’s sign-in status. If needed, run `codex login` or `claude auth login` in Terminal and click **Refresh sign-in** in Hitr. Credentials stay with the CLI.

Under **Model**, choose **Default model** to let the CLI decide, select a model from its list or choose **Custom model…** to enter a model ID. HITR reads the list from the signed-in CLI without sending a prompt. **Refresh sign-in** also reloads the list. Your plan determines which models you can use. Choose **Save provider**. Hitr remembers a separate model for each CLI across collections. **Off** disables the selection without signing you out.

**Test connection** sends a fixed prompt asking for `HITR_OK` through the saved provider. This can consume plan usage. The test runs in an empty temporary directory. Hitr supplies no notes, requests, plugin results or vault credentials. Selecting a provider leaves MCP and all grants unchanged.

Hitr looks for the CLI in `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, `~/.npm-global/bin`, `~/.volta/bin` and the NVM default when it names a specific installed version. Use a current CLI. Hitr runs Codex with `--ignore-user-config` and Claude Code with `--safe-mode`. Codex can still include global instructions from its own `AGENTS.md`. The test does not load your shell profile or inherit API keys from the environment.

## Find suggested notes

1. Save a signed-in AI provider, unlock the vault and enable MCP. In **Plugins**, connect the services you want and enable the relevant read-only tools. Enabling a tool gives all local MCP clients access while MCP is on and the vault is unlocked.
2. Open **Notes → Find suggestions**. Edit the prompt, for example “Find my outstanding reviews and issues due this week.” Include any channel IDs, project names or date ranges that will help narrow the search.
3. Choose one or more connected plugins or use **Select all**. Plugins with no enabled reads stay visible but unavailable. Click **Generate suggestions** to run once. Nothing runs on a schedule.
4. Review up to five drafts. HITR identifies the source and includes a link when it can validate a URL from the plugin. Edit the task and context, then choose **Accept as note** to create an unchecked task. **Dismiss** drops one draft. **Done** discards the remaining drafts.

The model chooses which tools to request. HITR supplies a catalog of enabled reads from the selected plugins and runs each request through its MCP permission checks. The model can request tool schemas and follow-up reads, such as listing Slack channels before reading messages. HITR allows up to three batches, 12 read calls including link lookups, and three minutes total. The selection limits which services are available. A run may use only some of them. No saved API requests or write tools are included.

Scans may use multiple model prompts and count toward your plan. Review [what data is shared](PRIVACY.md#local-ai-provider) before you start. **Cancel** stops the local scan. It cannot retract data already sent. Locking the vault or changing plugin access also stops the run. Check **Agent Access → Activity** for individual tool calls.

## Plugins

Open the **Plugins** tab in the API workspace. Search by app name or purpose and filter by category. **Add** shows available plugins. Select a provider for setup and tool permissions, or find it directly with ⌘K. **Manage** remembers successful connections on this HITR profile, including signed-out plugins. Disconnect a plugin to erase its saved credentials and tool grants, then use **Uninstall** to remove it from Manage. Neither action changes your account on the remote service.

HITR connects to hosted MCP servers and adapts the Slack and self-hosted Grafana APIs locally. It exposes the tools you enable to **all local MCP clients** through its existing bridge. Connect your agent once in **Agent Access & Environments → Connect your agent**. Enable MCP and unlock HITR to make selected tools available. No saved request environment grant is required. Clients supporting tool-list notifications can update immediately. Restart clients that cache the tool list.

**Tool switches grant ongoing access while HITR is unlocked and MCP is enabled.** All local MCP clients can use enabled tools without another prompt. Enabling a tool marked **May write** requires confirmation because it can change data at the provider. Disabled tools disappear from discovery. HITR also rejects calls from clients with an old tool list before sending anything to the provider. **Agent Access & Environments → Activity** records calls without storing their inputs. Saved API requests keep their own environment approval rules.

The switch above the list controls **All**, **Read-only** or **May write**, including all pages and tools hidden by search. HITR confirms both directions and shows how many permissions will change. When some tools are on, choose which direction to apply. **Enabled** shows just the tools agents can use and lets you turn them off individually.

When a tool call encounters a locked vault, Hitr opens a local password prompt in its floating window. You can also call `hitr_request_unlock` with no arguments. Enter your password only in Hitr. Unlocking restores existing grants for all enabled clients. Refresh the tool list and retry the blocked call yourself. Hitr never replays it automatically.

Discovery alone stays quiet. Prompts require an existing vault and enabled MCP access. Hitr limits prompts to one every 30 seconds across all clients.

Locking the vault or quitting closes live sessions. Unlocking starts fresh discovery for saved connections. Turning MCP off suspends agent access. Disconnecting or switching accounts deletes the local credentials and grants. An in-flight provider request may still finish.

### Optional provider names in MCP clients

The default `hitr mcp` command keeps a single connection for saved requests and all enabled plugins. Its tool names include the provider, as in `github_list_tags`. If an agent expects separate namespaces, use a local server entry per provider with the same executable and profile as the desktop. For example, the OpenCode 2.4.4 configuration fragment below keeps GitHub and Grafana names separate.

```json
{
  "mcp": {
    "servers": {
      "github": {"type": "local", "command": ["/absolute/path/to/hitr", "mcp", "--provider", "github"]},
      "grafana": {"type": "local", "command": ["/absolute/path/to/hitr", "mcp", "--provider", "grafana"]}
    }
  }
}
```

Use matching desktop and bridge builds that support the flag. Each bridge shows just that provider’s enabled tools and drops the provider prefix. Long or dotted tool names keep their shortened identifiers. For example, OpenCode can call `tools.github.list_tags`. Disabled access or a disconnected provider leaves the unlocked view empty. While MCP is enabled and the vault is locked, the only tool in this provider view is `hitr_request_unlock`. Unknown or unavailable providers fail at startup.

Each entry consumes one of the desktop’s eight concurrent local connections. Use the combined entry for broad catalogs or saved requests. Enabling both layouts in the same client duplicates tools. These views simplify discovery only. The desktop still grants tool access to all local clients, and each call checks the same account and permission as the combined entry.

### Provider setup

Open **Agent Access & Environments → AI agents and computer tools** to see connections and enabled counts. Choose a service to configure it. Use **Connect your agent** for an MCP-capable desktop client, including a computer-use agent. HITR provides tools through that client's local MCP connection. Screen capture, keyboard and mouse control stay with the client. There is no separate HITR computer-control permission.

After connecting, enable a single read and try the suggested prompt in the tool details. Check **Activity** for the provider, operation, duration and any safe failure message. Refresh the catalog after a permissions change. New tools start disabled. A refresh keeps only identical grants for the same identity. Resource-level access is enforced by the provider on every call. A listed tool can still fail for a restricted resource.

| Service | Start with | Example read |
| --- | --- | --- |
| Grafana | Cloud sign-in or a self-hosted service account | Find dashboards |
| Slack | Public client ID or existing app OAuth token | `slack_list_channels` |
| GitHub | CLI account, personal token or configured device flow | `github_list_branches` |

#### Hosted plugins

Choose **Continue in browser**. HITR already knows the server URL. Verify the service, organization and requested permissions in your browser. HITR has its own OAuth identity. Never paste another application's authorization link or use its client ID. Accounts, paid plans, organization policies and regional availability can restrict access.

HITR checks protected resource and authorization server metadata at connection time, requires PKCE S256 and public client support, and checks each endpoint against its expected HTTPS host. The browser returns to `http://localhost:47831/oauth/callback`. [MCP authorization](https://modelcontextprotocol.io/specification/2025-11-25/basic/authorization) supports several client identification methods.

1. For a registered **public** desktop client, set `HITR_<PROVIDER>_CLIENT_ID` in the native app's environment before launch. Use the uppercase tool prefix, for example `HITR_GRAFANA_CLIENT_ID`. A user can override this in **OAuth settings**. Do not pass a confidential client secret as an ID.
2. A distributor can set `HITR_MCP_CLIENT_METADATA_URL` to its own public HTTPS OAuth client metadata document, with matching client ID URL, callback, authorization code grant, code response and `token_endpoint_auth_method` set to `none`. HITR uses this only when the server advertises support and there is no configured ID.
3. With no usable ID, **Continue in browser** authorizes HITR to register a public client at the provider. This can create a remote registration before consent, even if the user then cancels. HITR caches that public ID for the current process, issuer, plugin and scopes. For repeated deployments prefer an approved ID or metadata document. On registration denial, ask the provider or administrator for a public client that permits the loopback redirect. A confidential-only provider needs a separate trusted backend.

These links lead to public discovery metadata. The scope sets are requests. Always review the actual consent screen, especially for bundled permissions. **May write** includes tools whose effects are unknown. HITR uses the official server’s read-only annotation when present without a conflicting destructive hint. This is a provider assertion, not an independent guarantee. The local switches and provider authorization both apply. For hosted connections the account label identifies the service endpoint. Verify the chosen account in the browser.

| Service | MCP server | Initial scopes | Optional additional scopes |
| --- | --- | --- | --- |
| Grafana | [mcp.grafana.com/mcp](https://mcp.grafana.com/.well-known/oauth-protected-resource/mcp) | `grafana:read grafana:query` | `grafana:write` |
| Notion | [mcp.notion.com/mcp](https://mcp.notion.com/.well-known/oauth-protected-resource/mcp) | `default` | Combined or provider default |
| Linear | [mcp.linear.app/mcp](https://mcp.linear.app/.well-known/oauth-protected-resource/mcp) | `read` | `write` |
| Canva | [mcp.canva.com/mcp](https://mcp.canva.com/.well-known/oauth-protected-resource/mcp) | `profile:read design:meta:read design:content:read folder:read asset:read comment:read` | `design:content:write folder:write asset:write comment:write` |
| Dropbox | [mcp.dropbox.com/mcp](https://mcp.dropbox.com/.well-known/oauth-protected-resource/mcp) | `account_info.read files.content.read files.metadata.read sharing.read` | `files.content.write files.metadata.write` |
| Stripe | [mcp.stripe.com](https://mcp.stripe.com/.well-known/oauth-protected-resource) | `mcp` | Combined or provider default |
| Atlassian | [mcp.atlassian.com/v2/mcp](https://mcp.atlassian.com/.well-known/oauth-protected-resource/v2/mcp) | `read:me read:account offline_access read:jira:agent-interface search:jira:agent-interface read:confluence:agent-interface search:confluence:agent-interface` | `write:jira:agent-interface write:confluence:agent-interface` |
| Vercel | [mcp.vercel.com](https://mcp.vercel.com/.well-known/oauth-protected-resource) | `openid offline_access` | Combined or provider default |
| monday.com | [mcp.monday.com/mcp](https://mcp.monday.com/.well-known/oauth-protected-resource/mcp) | Provider default | Combined or provider default |
| Airtable | [mcp.airtable.com/mcp](https://mcp.airtable.com/.well-known/oauth-protected-resource/mcp) | `data.records:read schema.bases:read data.recordComments:read workspacesAndBases:read` | `data.records:write data.recordComments:write` |
| ClickUp | [mcp.clickup.com/mcp](https://mcp.clickup.com/.well-known/oauth-protected-resource/mcp) | `read` | `write` |
| Webflow | [mcp.webflow.com/mcp](https://mcp.webflow.com/.well-known/oauth-protected-resource/mcp) | Provider default | Combined or provider default |
| Wix | [mcp.wix.com/mcp](https://mcp.wix.com/.well-known/oauth-protected-resource/mcp) | `offline_access` | Combined or provider default |
| Amplitude | [mcp.amplitude.com/mcp](https://mcp.amplitude.com/.well-known/oauth-protected-resource/mcp) | `all:read offline_access` | `all:write` |
| PostHog | [mcp.posthog.com/mcp](https://mcp.posthog.com/.well-known/oauth-protected-resource/mcp) | `project:read query:read insight:read feature_flag:read` | `insight:write feature_flag:write` |
| Netlify | [mcp.netlify.com/mcp](https://mcp.netlify.com/.well-known/oauth-protected-resource/mcp) | `offline_access read` | `write` |
| Klaviyo | [mcp.klaviyo.com/mcp](https://mcp.klaviyo.com/.well-known/oauth-protected-resource/mcp) | Provider default | Combined or provider default |
| Fireflies | [api.fireflies.ai/mcp](https://api.fireflies.ai/.well-known/oauth-protected-resource/mcp) | `profile askfred.read` | `askfred.write meetings.upload` |
| Todoist | [ai.todoist.net/mcp](https://ai.todoist.net/.well-known/oauth-protected-resource/mcp) | `data:read_write` | Combined or provider default |
| Granola | [mcp.granola.ai/mcp](https://mcp.granola.ai/.well-known/oauth-protected-resource/mcp) | `mcp offline_access` | Combined or provider default |
| Semrush | [mcp.semrush.com/v2/mcp](https://mcp.semrush.com/.well-known/oauth-protected-resource/v2/mcp) | `mcp.access offline_access` | Combined or provider default |

#### Coming soon

Gmail, Google Calendar and Google Drive require an administrator-provisioned desktop client and secret. Outlook Email and Outlook Calendar require a registered Entra client. These five integrations have no sign-in or tool access in this build. HITR leaves existing records intact. Slack remains available because it also supports an approved token.

#### Grafana

For [Grafana Cloud MCP](https://grafana.com/docs/grafana-cloud/ai-tools/mcp-servers/cloud-mcp/) choose **Continue in browser**. The organization must enable Assistant and grant the Cloud MCP User role or equivalent `cloud-mcp:access`. Sign in through Grafana and select a stack if prompted. Write access can require additional administrative approval. Review grants under the Grafana AI connector settings.

For **Self-hosted Grafana or service account**, use the following alternative.

Enter the base URL, including any deployment subpath, without an API suffix or credentials. Check the host carefully before supplying a [Grafana service account token](https://grafana.com/docs/grafana/latest/administration/service-accounts/). HITR sends the token to that instance and blocks redirects. An interactive SSO session in your browser is separate. No local Grafana MCP binary is required.

Discovery requires `GET /api/access-control/user/permissions`. Use a narrowly scoped account with the actions you need.

- `dashboards:read` enables search and dashboard lookup.
- `datasources:read` enables a limited listing of data sources. Add `datasources:query` to run PromQL and LogQL. HITR checks the UID and source type before querying. Supply Unix millisecond strings for `from` and `to`, up to 24 hours apart. Use smaller ranges for large results.
- `annotations:read` enables annotation listing. `annotations:create` with organization access enables adding an organization annotation.

This adapter uses Grafana’s [HTTP API](https://grafana.com/docs/grafana/latest/developers/http_api/), including legacy `/api` routes being deprecated from Grafana 13. Check endpoint availability when upgrading. A proxy that redirects requests to a login page needs an API route accepting bearer tokens.

#### Browser sign-in for Slack

Use an approved public desktop app and register this exact callback for each provider.

```text
http://localhost:47831/oauth/callback
```

HITR binds only to IPv4 loopback during sign-in. The system browser handles the organization's sign-in policies, including federated SSO where configured. The request uses a random state and PKCE S256. Finish within five minutes. If the port is busy, finish the other sign-in first. Enter the public Slack client ID in Plugins or supply `HITR_SLACK_CLIENT_ID` at launch. Never embed a client secret, access token or refresh token.

**Slack** uses the [Web API](https://docs.slack.dev/apis/web-api/) with a Slack app configured for [desktop PKCE](https://docs.slack.dev/authentication/using-pkce/). Slack treats enabling PKCE as a one-way public-client change. Consult your app owner first. Browser sign-in requests user scopes only. Workspace approval and Slack distribution rules may apply.

- Start with `channels:read`, `channels:history` and `users:read`. Optional private channels need `groups:read` and `groups:history`. Message search needs `search:read` where available. Posting and reactions request `chat:write` and `reactions:write`.
- Alternatively, import an existing user or bot OAuth token instead. HITR checks `auth.test` and the granted scopes. Bot sessions omit channel thread replies and message search. For history and replies, use the returned `response_metadata.next_cursor` as `cursor`. Each call requests up to 15 messages. [Slack rate limits](https://docs.slack.dev/apis/web-api/rate-limits/) depend on app distribution and method.

#### Saved connections and failures

HITR stores credentials, refresh tokens, account details and approved tool fingerprints in the profile’s encrypted `vault.age`. Empty installation markers from earlier builds contain no credentials. Sign in once to migrate these installations. New tools, changed definitions and replacement sign-ins start with access off. An older build cannot preserve the new fields if it rewrites the vault. Keep an encrypted backup before downgrading.

HITR respects provider expiry and refreshes on demand when supported. A rejected token or lost authorization blocks tools and leaves the record available for reauthentication. If a connection cannot be restored, open **Plugins → Manage** and retry or sign in again. Imported tokens require manual replacement after expiry. Disconnect deletes the local record. Use the provider’s settings to revoke remote access.

The API and hosted MCP adapters honor numeric `Retry-After` delays on HTTP 429. They never automatically replay tool calls. If a write times out or its result is withheld, check the destination before trying again. Returned messages, logs and dashboards can contain private or untrusted content. Enable only tools you trust every connected local client to use.

### GitHub

1. Open **Plugins → GitHub** and select a sign-in method. **Use GitHub CLI** lists signed-in accounts on GitHub.com. Select a login to connect without changing the [active CLI account](https://cli.github.com/manual/gh_auth_token). You can also use a [fine-grained personal access token](https://github.com/settings/personal-access-tokens/new) limited to the repositories and permissions you need. The masked input clears on submission. HITR saves a copy in the encrypted vault, including when you import from gh.
2. Check the account shown next to **Connected**. **Switch account** signs out and clears existing grants before you choose another login. Each provider has one active account at a time.
3. All GitHub tools start off. Filter by **Read-only**, **May write** or **Enabled**, or search by name, identifier or description. Select a name to expand its details. Each page shows up to 25 tools.
4. HITR discovers [GitHub’s full and read-only catalogs](https://github.com/github/github-mcp-server/blob/main/docs/remote-server.md) in separate sessions. Reads use the restricted endpoint even if the full server also offers a tool with the same name. Other tools need an extra confirmation to enable. Availability and repository access depend on account permissions, token scopes and organization rules.
5. Select **Refresh GitHub tools** next to the tool count to reload both catalogs. New and changed tools start off. Unchanged tools keep their existing permissions for the same account. If GitHub rejects the session, reconnect.
6. To try a read, turn on **List branches**, expand its row and copy the example prompt into your connected agent. Turn the tool off to revoke access.

For maintainers, set `HITR_GITHUB_CLIENT_ID` at build time or at launch (a build setting takes precedence) to the public client ID of a registered GitHub App with [device flow enabled](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app#using-the-device-flow-to-generate-a-user-access-token). This adds **Continue in browser**. Users enter a one-time code on GitHub. Never embed a client secret. The GitHub CLI option requires a recent `gh` in a supported system or Homebrew location and an existing login for github.com.

### Transport and limits

HITR supports GitHub’s session-based event streams and JSON responses. It shares text and structured tool results, including text from embedded resources. HITR limits formatted inputs to 8 KiB and responses to 128 KiB. HITR rejects oversized results and known credential matches. An upstream operation may already have completed if HITR cannot display its result. Check the destination service before retrying a write.

## Connect a local client to saved requests

1. Open the **Agent Access & Environments** tab and turn on **Enable MCP**. The setting is off by default and is remembered across launches. Previous per-request grant files do not enable this setting.
2. Unlock the vault and go to the **Environments** section on the same page. Choose **Set access** beside a test environment. Keep **Approval required** and **In 5 minutes**, then choose **Grant access**. No environments are enabled by default.
3. Select the **Copy configuration** icon and add the copied configuration to your MCP client. Set the server command to the installed Hitr executable and pass `mcp` as its argument.
4. Keep Hitr open. Ask your client to use `search_requests` to find a saved request and run it with `send_request`. Both tools pause when the vault locks or MCP is disabled.

## Choose a mode and expiry

- **Approval required** holds every saved request for review, including GET and HEAD. Searching for saved requests does not require a decision.
- **Fully approved** sends every method without asking, including writes and deletes. This preserves the behavior of existing permanent grants.

**Expires** controls how long either mode lasts. Choose 5, 10, 30 or 60 minutes, or **Until revoked** to keep the mode across launches. Timed grants end when Hitr quits. **Edit** replaces a grant and starts the selected duration from the time you save. **Revoke** removes access. Changing a grant cancels pending approvals. An operation already sent to a remote server may still complete.

Both modes apply to all local MCP clients. The full JSON and response switches do not change approval requirements. Manual sends are unaffected.

## Review a request

Open **Agent Access & Environments → Activity** in the main window, or click the floating badge when the main window is closed. Check the method, saved name, environment, initial destination and body preview before choosing **Allow once** or **Deny**. Only the first decision counts. New requests wait behind older ones, each with a separate 60-second deadline.

Denying a request, letting it expire, locking the vault or revoking the grant while it waits prevents the send.

The preview omits headers and query values and hides binary bodies or bodies over 16 KiB. Known secrets and common JSON credential fields are redacted. A preview may still contain sensitive data. If you cannot verify a request, deny it and inspect the saved request in the API editor. HTTP methods alone cannot guarantee that an endpoint has no side effects.

## Tools

| Tool | What it does |
| --- | --- |
| `search_requests` | Finds saved requests by name, ID, or method and returns each request's `input_schema` and the available environments. Send an empty query to browse. Pass back `next_offset` as `offset` to get another page. |
| `send_request` | Runs a saved request by its exact ID with an allowed environment and optional `inputs`. |

Use the schema's `query` and `body` objects to set filters for one call. For example, a saved list request might accept `"inputs": { "query": { "state": ["active", "pending"], "limit": 10 } }`. Available inputs are OpenAPI query parameters and typed JSON body fields, including nested objects and arrays of objects. Unknown and protected fields are rejected at every level. Hitr keeps saved values for fields you leave alone and omits optional empty query parameters unless the spec permits empty values. Saved nested objects and environment-bound values remain under desktop control.

For complete payloads such as dashboard definitions, turn on **Allow full JSON bodies** under **Agent Access & Environments → Sharing and inputs**. The setting applies to the current collection, defaults to off, and persists across launches. Clients with access to an allowed environment can then send `inputs.json_body` for any saved JSON request whose body uses literal values. Hitr sends that object verbatim for the current call and uses the saved method, URL, headers, and authentication. The destination API validates the JSON. Use typed inputs for saved bodies that reference environment variables.

Hitr saves input schemas on OpenAPI import. For older imports, keep the original spec as `openapi.yaml` or `spec.yaml` at the collection root (`.yml` and `.json` also work) and reload the collection. Hitr matches the saved method and URL to the spec.

MCP can use every saved request with an allowed environment. Saved requests can change remote data, and a fixed URL or an allowed environment can point to the same server as a disallowed environment. Keep MCP enabled only if you want local clients to have that access while Hitr is unlocked.

Hitr uses the saved method, destination, headers, and auth, and applies typed filter values for the current call only. It attaches credentials in the desktop process, checks the selected environment’s `baseUrl` origin when configured, and uses HTTPS, following up to five redirects within the original origin. Redirects to another origin or to HTTP are not followed. Results include HTTP status, latency, and up to 128 KiB of response data. `body_omitted_reason` reports `size_limit`, `invalid_utf8`, or `credential_match`. An API response can still contain sensitive data. Turn on **Share full response** under **Sharing and inputs** to send the entire UTF-8 response body to your MCP client and LLM, lifting the 128 KiB limit and replacing known credentials with `[REDACTED]` instead of omitting the body. Redaction covers saved vault secrets and request credentials, including URL-encoded and JSON-escaped forms, and common JSON credential fields such as `access_token` and `password`. Unknown credentials and other sensitive data may still be included, and large responses increase client context usage. The toggle is off by default, remembered across launches, and applies to all allowed environments. Invalid UTF-8 bodies are still omitted; vault and environment restrictions still apply.

MCP uses a private local socket and the [stdio transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports). The socket limits access to the local user account.
