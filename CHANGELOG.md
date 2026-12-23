# Release notes

## Unreleased

## 0.5.8 (2026-12-24)

- Detect signed-in GitHub accounts on older versions of the GitHub CLI.
- Clarify plugin sign-in options, connection errors, and which tools agents can use.
- Speed up large OpenAPI imports by syncing new files together.
- Treat `hide_secret=true` and `hide_secret=false` in URLs and query parameters as flags so they no longer prompt for a vault unlock.
- Reduce copying during MCP tool discovery and calls, and skip redundant credential scans for responses without JSON escapes.

## 0.5.7 (2026-12-22)

- Browse notes in the workspace sidebar. Press **⌘F** to search titles and text in either window, then use the arrow keys and Enter to open a match.
- Pin notes, organize them in folders, and filter for open tasks or reminders.
- Add code blocks, quotes, and strikethrough in the editor. Find **Hide completed tasks** in Note options.
- Keep the floating button circular with a smaller Hitr logo. Use the Requests tab to leave the Plugins catalog.
- Unlock the vault in Hitr’s floating window when an MCP call is blocked. The password stays in Hitr. Retry the call after unlocking.

## 0.5.6 (2026-12-17)

- Open Settings from the top bar and adjust appearance and tint inside Settings.
- Simplify the Hitr app icon to two tilted outlines.
- Group formatting, task, and reminder controls in Notes with clearer icons and a toolbar that wraps in narrow windows.

## 0.5.5 (2026-12-16)

- Make environment rows more compact by showing agent access status beside the variable count.
- Remove yellow highlighting based on `prod`, `production`, and `live` environment names.

## 0.5.4 (2026-12-16)

- Add a plugin catalog with persistent connections and provider-specific MCP tools.

## 0.5.3 (2026-12-16)

- Add icons to the workspace tabs and underline the active tab in the top bar.
- Use the same themed background for the full-window Notes and Requests tabs.

## 0.5.2 (2026-12-16)

- Bring MCP settings, activity, environment variables, and per-environment permissions into the Agent Access & Environments tab.
- Add a full-window Notes tab for the existing notebook, tasks, and reminders. The floating notes icon hides while the main window is open and returns when it closes.

## 0.5.1 (2026-12-15)

- Simplify request tabs and remove the redundant environment access note.

## 0.5.0 (2026-12-15)

- Redesign the macOS API workspace and add ⌘K request actions.

## 0.4.2 (2026-12-14)

- Unlock the vault directly from Agent activity and keep its state in sync across windows.
- Refresh the agent access and settings toolbar icons.

## 0.4.1 (2026-12-14)

- Darken backgrounds, panels, selections, and borders in the API workspace and floating notes while keeping text and syntax colors unchanged.

## 0.4.0 (2026-12-14)

- Choose Fully approved or Approval required per environment, with an independent expiry. Approval required asks before every MCP send, including GET and HEAD. Existing permanent grants remain fully approved.
- Inspect recent MCP activity in memory and pause agent access by locking the vault from the floating panel.
- Allow complete JSON request bodies per collection when explicitly enabled in MCP settings.
- Open APIs directly from the welcome screen and try three public sample collections, including an isolated MCP demo.

## 0.3.7 (2026-12-10)

- Align temporary MCP access actions with their environments and improve their accessible labels.
- Make the environment manager more compact and keep its actions visible while scrolling.

## 0.3.6 (2026-12-05)

- Grant MCP clients temporary access to an environment, with automatic expiry and early revocation.

## 0.3.5 (2026-12-02)

- Switch between stacked and side-by-side request layouts with two toolbar buttons.
- Open the cURL and OpenAPI import dialogs directly from the request sidebar. Import into an existing collection using a relative folder or its full path.
- Preview large OpenAPI specs faster while the desktop interface stays responsive.
- Unlock the vault before viewing environment settings. Saved secrets appear as dots and empty secret fields show “Not set.”

## 0.3.4 (2026-12-02)

- Add web links to notes with the Link button or ⌘K; paste a web address to insert a link, and ⌘-click to open it in your default browser.
- Improve the API layout selector and add direct access to MCP settings from the toolbar.

## 0.3.3 (2026-11-30)

- Choose a remembered stacked or side-by-side API layout; narrow windows use the stacked view automatically.
- Resize the request and response panels with the pointer or arrow keys in either layout.
- Improve secondary-label readability and emphasize the current request, environment, and Send action.

## 0.3.2 (2026-11-29)

- Keep new tasks and the cursor visible when pressing Enter in a collapsed task stack.
- Hide the reminder control on empty tasks unless a reminder is already set.
- Put credential locking and light/dark controls in the API workspace top bar.

## 0.3.1 (2026-11-29)

- Keep update checks and downloads working when one of GitHub's resolved download addresses is unreachable.
- Show clearer messages for update connection failures and timeouts.

## 0.3.0 (2026-11-29)

- Adopt MIT with Commons Clause 1.0 to restrict resale while allowing personal and internal business use; preserve earlier MIT grants and third-party notices.
- Preserve the floating notes launch and existing notes, reminders, task stacks, and notebook Undo.
- Compose API requests as drafts without configuring credentials or choosing a folder first.
- Send and copy the current editor state through shared request preparation.
- Correct API-key placement defaults and protect recognized saved credentials in the vault.
- Preserve existing collection examples, unknown fields, and unrelated YAML comments; detect external file edits.
- Recover deleted requests and environments, and export collection/notebook backups.
- Add request cancellation, timeout and response preview limits, execution context, and accessible history.
- Simplify collection/environment navigation and make keyboard/dialog behavior consistent.
- Explain unsupported import options and collection load errors.
- Regenerate icons from an opaque vector source to improve their appearance in the Dock.
