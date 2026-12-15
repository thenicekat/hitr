# Agent access (MCP)

The activity panel and approvals require Hitr 0.4.0 or later. **v0.3.7 sends all allowed requests immediately**, including temporary writes.

## Connect a local client

1. Open the **Agent Access & Environments** tab and turn on **Enable MCP**. The setting is off by default and is remembered across launches. Previous per-request grant files do not enable this setting.
2. Unlock the vault and go to the **Environments** section on the same page. Choose **Set access** beside a test environment. Keep **Approval required** and **In 5 minutes**, then choose **Grant access**. No environments are enabled by default.
3. Select the **Copy configuration** icon and add the copied configuration to your MCP client. Set the server command to the installed Hitr executable and pass `mcp` as its argument.
4. Keep Hitr open. Ask your client to use `search_requests` to find a saved request and run it with `send_request`. Both tools pause when the vault locks or MCP is disabled.

## Choose a mode and expiry

- **Approval required** holds every MCP send for review, including GET and HEAD. Searching for saved requests does not require a decision.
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
