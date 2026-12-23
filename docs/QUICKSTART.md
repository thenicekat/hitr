# Your first few minutes with Hitr

Click the floating icon and choose **Open APIs** in the welcome screen or **APIs** in the note header. Hitr saves the current note and hides the floating icon when the main window opens.

## Choose an appearance

Select **Settings** in the top bar. Choose **System**, **Light**, or **Dark**, then try **Linen**, **Rose**, **Sage**, **Sky**, or **Graphite**. Changes apply to both windows. In Notes, choose a tint in **Preferences** and press **Done**. Existing installations keep their light or dark preference. New profiles follow macOS.

## See an agent call your API

The [Playground demo](../examples/README.md) runs a local MCP client against a public test API with a disposable profile. To use your own client, follow [agent setup](AGENT_ACCESS.md).

An amber count on **Agent Access & Environments** or the floating icon means a request needs review. Select it to inspect the destination and body preview. **Approval required** asks before every call, including GET and HEAD. **Fully approved** skips review for every method. Either mode can expire on a timer or stay enabled until revoked.

## Send a request

1. Paste a complete HTTP or HTTPS URL into the address field. You can also paste a cURL command.
2. Choose the HTTP method if needed, then select **Send** or press ⌘Enter.
3. Inspect the status, elapsed time, displayed body size, destination, headers, and body. Use **Cancel** while a request runs.
4. Give the request a name and choose **Save** when you want to keep it. Future edits autosave; Send always uses the current editor contents.

![A sample order request with query parameters above the JSON response.](media/request-workspace.png)

Select the **Side by side** icon in the top bar to compare a request and its response in a wide window. Narrow windows use the stacked layout automatically; your choice is remembered. Drag the divider to resize the panels, or focus it and use the arrow keys: left/right side by side, up/down stacked.

Public requests work without creating a vault or environment. Requests time out after 30 seconds. Response previews stop at 5 MB, and binary responses show an explanation instead of garbled text.

## Navigate the workspace

Press **⌘K** or select **Commands**. Type a request name, method, path, URL, or action such as “Import cURL”. Use ↑ and ↓ to choose a result, Enter to open it, or Esc to cancel. The command menu searches the entire collection even when the sidebar is filtered.

Combine terms like `post orders` or abbreviate a name like `lstord` for “List orders”. Choose **Requests** or **Commands** to narrow the results. With a request selected, press **⌘K** again for **Actions**. You can open the request, copy a redacted cURL command (**⇧⌘C**), or copy its collection-relative path. **Esc** returns to the results. Opening a request never sends it. The three most recently opened requests stay in memory until you switch collections or quit.

![Request actions in dark mode with the redacted cURL option selected.](media/request-actions.png)

Select a folder to collapse or expand it. Filtering includes collapsed requests. Press **⌘\** to hide or restore the sidebar.

With a request tab focused, use ← and → to switch between parameters, headers, body and authentication. Home and End go to the first and last tabs. In a JSON response, press **⌘F** and search for a value to see it with its parent keys, or search for an object or array name to see its contents. Clear the search to restore the previous folds.

## Use credentials

Open **Auth** and choose Bearer token, API key, or Basic. An API key goes in a header unless you explicitly choose query placement. Environment authentication uses the environment's `bearerToken` variable.

Credentials typed in an unsaved draft remain in memory. Before saving supported authentication values or sensitive headers/query values, select **Unlock vault** in the API toolbar. Hitr saves their values in its encrypted vault and writes references into the collection. A forgotten vault password cannot be recovered. Credentials lock after 15 minutes without app or agent activity.

A draft containing unsaved literal credentials is not written to the workspace preferences. Save it securely before quitting if you need to keep it. Arbitrary request bodies and custom fields can contain sensitive data; inspect them before sharing.

## Organize and import

**My collection** is the built-in folder for saved requests and environments. Select the name in the sidebar to see the folder path. **Show in Finder** opens that folder. **Switch collection folder…** opens a different collection in Hitr. You can return to **My collection** or another recent folder from the same menu.

Beside **New request**, use the terminal icon to import a cURL command or the document icon to import an OpenAPI file. cURL supports headers, query strings, JSON/text bodies, Basic authentication, and literal cookies. Unsupported options such as multipart uploads or proxy configuration produce an explicit error; Hitr does not silently drop them. The first newly imported request opens after import.

The environment selector in **Requests** chooses the environment for sending. Use the **Environments** section in **Agent Access & Environments** to create environments, edit variables, or manage agent access. The gear beside the selector opens the same tab. Check the actual URL before sending. Variables use `{{name}}` references. Missing values are named in an error before anything is sent.

## Return to your work

Switch between **Requests** and **Notes** in the top bar. Hitr remembers your selected request and environment for the collection and keeps a public untitled draft locally.

**History** is available before sending again. Each recorded response includes its original environment and time. Renaming a request changes its display name without breaking history.

Use a request's actions menu to copy cURL, duplicate it as a draft, or move it to deleted files. Copying includes credentials only when you explicitly choose that action. Restore a deleted request or environment from Settings. Deleted notes continue to use the notebook's Undo action.

## Notes, tasks and reminders

In the main Notes sidebar, **Find suggestions** uses a prompt and the connected plugins you select to draft tasks for review. [Set up an AI provider and choose read permissions](AGENT_ACCESS.md#find-suggested-notes) before generating suggestions.

Open **Notes** to see the note list in the sidebar and edit the selected note on the right. In the floating window, click the note title to see the same list. Press **⌘F** to search titles and text. Use the arrow keys to choose a result, Enter to open it, or Escape to resume writing.

Choose **Organize note** to pin a note or move it to a folder. Type a new folder name to create one. Clearing the name removes the note from its folder. The **All notes** menu filters by folder, pinned notes, open tasks, or reminders.

The formatting toolbar includes headings, quotes, code blocks, strikethrough, lists and links. Use **Note options** to hide completed tasks.

Use the checkbox button to make a task and **Remind** beside it to choose a time. The note footer shows due reminders and takes you to the matching line. The floating icon also glows when a reminder is due.

## Links in notes

Paste a complete HTTP or HTTPS address to insert a link. To link existing text, select it and choose **Add or edit a link** in the formatting toolbar or press **⌘K**. Put the cursor inside a link and use the same control to change its address or remove the link while keeping its text.

**⌘-click** (or Ctrl-click) a link to open it in your default browser. Ordinary clicks let you edit the note. Only HTTP and HTTPS web addresses are supported; file links and other URL schemes are not opened. Links are saved with the note, and do not fetch previews or load websites automatically.

## Keyboard

| Shortcut | Action |
|---|---|
| ⌘N | Create a note in the Notes tab or open the API draft elsewhere |
| ⌘K | Search requests and actions in the API workspace |
| ⌘F | Search notes or find text in the JSON response |
| ⌘\ | Show or hide the sidebar |
| ⌘Enter | Send the current request |
| ⌘S | Save the current API request immediately |
| Escape | Close a dialog |
| ↑ / ↓ on a request row | Move between requests |
| ⌘⇧L in notes | Toggle a task checkbox |
