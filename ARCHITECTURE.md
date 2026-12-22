# Architecture

Two Rust crates in one workspace:

- `hitr-ui` (root `Cargo.toml`) — Dioxus frontend, compiles to WASM, runs in the WebView.
- `hitr` (`backend/`) — Tauri v2 backend, native Rust, runs on the host.

They communicate via Tauri's IPC bridge — the frontend calls Rust functions marked `#[tauri::command]` through `invoke("cmd_name", args)`.

## Workspace and appearance

The main window keeps collection, execution and draft state in
`frontend/app/mod.rs`. The library groups a batch of requests by folder.
Commands search the collection independently. The response component reads
the current result and history through signals, and the JSON tree renders only
the visible rows. The layout falls back to a stacked editor below 1100 points.

Both crates compile `shared/preferences.rs`. Older profiles retain their
manual appearance. New profiles follow the system. A separate tint choice
defaults to Linen. The existing preferences event synchronizes both windows.
`assets/shared/theme.css` defines the palettes and materials. The workspace
uses a transparent title bar with Tauri sidebar vibrancy. On macOS 26 or later
`backend/src/material.rs` also hosts the main web view in an AppKit glass view,
including when the window is recreated. The editor surface stays opaque.
Reduced transparency uses a solid frame and reduced motion disables transitions.

## Notes and reminders

The Notes tab and floating window share `frontend/notes/mod.rs`. A note is rich-text HTML, with
stable `data-task-id` attributes on actionable blocks and optional
`data-done` / `data-remind-at` attributes. There is no separate task database:
editing or deleting the line also edits or deletes its reminder.

`frontend/notes/library.rs` renders the workspace sidebar and the floating note picker.
Both use the plain text and task lines derived by `assets/notes/note-content.js`
from sanitized HTML. Folder names and pin state live alongside each note in
`shared/notes.rs`. Older books default to unpinned notes with no folder.
`assets/notes/note-editor.js` adds transient checkbox/reminder controls, which the
sanitizer excludes from saved HTML. It disposes document listeners and timers
when the editor unmounts.

The frontend compares persisted deadlines with the current wall clock. A due
line in any note lights the whole floating icon. Opening it selects the source
note and reveals the line; only completion, clearing, or rescheduling handles
the reminder. Hitr has to be running to display the cue. No system alarm is
registered, and no per-second disk writes are needed.

`backend/src/notes_store.rs` retains atomic note saves and imports the earlier
Focus queue into a note once, leaving the source file intact. A failed optional
import returns a visible warning without preventing access to existing notes.

Deletion captures the current draft and its original position in a single
`deleted_note` record in `notes.json`, alongside the remaining notes, in one
atomic write. Undo reserves that note's ID and inserts it into the current
book rather than replacing the book with an older snapshot. An untouched blank
created after deleting the final note is removed on Undo; edited replacements
are retained. The undo record survives relaunch and is cleared by restoration,
dismissal, or the next deletion. `focus_imported` records legacy migration
independently of the imported note so deletion cannot bring old tasks back.

`frontend/notes/onboarding.rs` renders the three-step walkthrough inside the expanded
notes window, before the first editor mounts. Its checkbox, glow, and API
previews use component state only. `notes.json` records `onboarding_complete`;
fresh installs start with `false`, while older books missing the field and
installs with legacy data count as returning users. Finishing or skipping
persists completion atomically. Preferences can replay the walkthrough after
saving the current draft; replay leaves persisted completion and note content
alone. Closing the panel keeps an unfinished walkthrough pending.

```
┌────────────────── window (WKWebView on macOS) ─────────────────┐
│  ┌──── Dioxus WASM ────────────────────────────────────┐       │
│  │  App component, signals, RSX layout, event handlers │       │
│  │              │                                      │       │
│  │              │  invoke("fire_request", {…})         │       │
│  └──────────────┼──────────────────────────────────────┘       │
│                 │                                              │
└─────────────────┼──────────────────────────────────────────────┘
                  ▼   Tauri IPC (JSON over local socket)
┌─────────────── Tauri host (native Rust) ─────────────────────┐
│  #[tauri::command] fns → loader / http / vault / curl        │
│  filesystem, reqwest, age encryption, keychain (deprecated)  │
└──────────────────────────────────────────────────────────────┘
```

## File layout

```
hitr/
├── Cargo.toml                # frontend crate + workspace root
├── Dioxus.toml               # dioxus-cli config (dev port, watch paths)
├── frontend/                 # frontend (WASM)
│   ├── main.rs               # launch the notes or API workspace
│   ├── app/                  # API workspace, editors, dialogs, and agent help
│   │   └── mod.rs            # workspace state, toolbar, and request list
│   ├── notes/                # floating notebook and onboarding
│   │   └── mod.rs            # notebook state and layout
│   ├── api.rs                # thin Tauri invoke wrappers, one per command
│   └── types.rs              # shared types and frontend views of backend state
├── shared/                   # Rust types compiled by both crates
│   ├── model.rs              # collections, request schemas, responses, and imports
│   ├── notes.rs              # notebook, organization and undo records
│   ├── plugins.rs            # plugin catalog and settings
│   └── preferences.rs        # notebook preferences
├── assets/
│   ├── icons/                # editable icon and image sources
│   ├── notes/                # notebook styles and scripts
│   ├── shared/               # theme shared by both windows
│   └── workspace/            # API workspace styles and scripts
├── backend/
│   ├── Cargo.toml            # backend crate
│   ├── tauri.conf.json       # window size, bundle id, CSP
│   ├── build.rs              # tauri-build codegen entrypoint
│   └── src/
│       ├── main.rs           # `hitr_lib::run()` shim
│       ├── lib.rs            # command handlers + AppState + Tauri Builder
│       ├── paths.rs          # collection, configuration, and notebook locations
│       ├── loader.rs         # walk collection dir, parse request/env YAML, write back
│       ├── http.rs           # reqwest-based fire, {{var}} substitution
│       ├── vault.rs          # age-encrypted secrets file
│       └── curl.rs           # tokenizer + parser for `curl` command strings
├── ARCHITECTURE.md           # you are here
├── README.md
└── LICENSE
```

## Startup sequence

1. Tauri host launches → `run()` in `lib.rs`:
   - reads `~/Library/Application Support/hitr/config.json` for last-known collection root (preserves an existing `~/collections/default`, otherwise creates a collection in application storage)
   - constructs `AppState { root, collection: None, vault: locked }`
   - starts the notes window at icon size and keeps the API window hidden → serves `dist/` (built by `dx serve` in dev, `dx bundle` in release)
2. Each WebView loads the WASM bundle. `?notes=1` mounts `Notes`; the API window mounts `App`.
3. `App::use_hook` fires once, including while its window is hidden:
   - `load_all()` loads the collection, restores the selected request/environment and safe draft from local preferences, and checks credential status.
   - On mount, `assets/workspace/workspace.js` attaches the divider, keyboard shortcuts and input focus handling to the rendered workspace.
4. Opening APIs from the floating note saves pending edits, collapses and hides the floating window, and shows the main window. Closing the main window brings back the floating icon and refreshes its notebook.
5. The main window keeps the request editor and notebook mounted across tab switches. Agent settings, activity, environment variables, and MCP grants share **Agent Access & Environments**. Public API interaction is available while the vault is locked.

The floating notebook observes its WebView size to synchronize the expanded editor.
The main notebook saves pending changes before allowing the native window to close.

## Data flow — firing a request

```
user click [send]
    │
    ▼
fire callback in App                         (frontend/app/mod.rs)
    │  invoke("fire_request", {req, envName, executionId})
    ▼
lib.rs::fire_request                         (backend/src/lib.rs)
    │  looks up Request + Env from AppState.collection
    │  uses the supplied editor snapshot and optional unlocked vault cache
    ▼
http.rs::fire                                (backend/src/http.rs)
    │  resolve_env_vars(env, vault)          // secrets from vault, non-secrets inline
    │  substitute {{var}} in url + headers + body
    │  early-fail with named vars if any {{…}} left in url
    │  reqwest::Client → ..send().await
    ▼
FiredResponse { status, latency_ms, headers, body, is_json }
    │  (returned as JSON over IPC)
    ▼
App::response signal set → view re-renders
```

## Storage — how each type of data lives

| Kind | Format | Location | Notes |
|---|---|---|---|
| Requests | YAML | `<root>/<folder>/<name>.yml` | We write these back via `loader::write_request` when the user saves edits. Runtime fields (`path`, `rel_path`, `id`) stripped before write. Format matches Bruno's for round-trip compat. |
| Envs | YAML | `<root>/environments/<name>.yml` | Contains variable *names* only. Non-secret values inline. Secret values are absent — they're in the vault. |
| Secrets | age-encrypted JSON | `~/Library/Application Support/hitr/vault.age` | Passphrase-derived key, ChaCha20-Poly1305. Written atomically via tmp+rename. |
| Config | JSON | `~/Library/Application Support/hitr/config.json` | Collection root, recent folders, per-collection selection/safe draft, and history preference. |

## Reactivity model

Dioxus 0.7 signals. Rules that matter:

- `.read()` inside a component subscribes it to that signal.
- `.peek()` reads without subscribing — use inside `use_hook` / event handlers to avoid re-render loops.
- `use_hook(|| …)` runs once per component instance (like React `useRef` init).
- `use_effect(|| …)` runs on every render where a subscribed signal changed — dangerous when the effect writes to signals it also reads. Prefer `use_hook` + explicit callback for one-shot side effects.
- `use_callback(|arg| …)` returns a stable `Callback<T>` — pass to child components to avoid prop-eq breakage.
- `use_memo(|| …)` recomputes only when subscribed inputs change.

The request list renders an initial batch of 300 matches and offers **Show more requests**. Search checks the complete collection before batching. Request rows are keyboard-focusable buttons.

## Tauri IPC contract

The backend registers `#[tauri::command]` functions in `run()`. Each `command!` declaration in `frontend/api.rs` generates an async wrapper with the same name and converts its argument names to camelCase. Nested fields keep their Serde names. Both crates use `shared/model.rs` for the collection data that crosses this boundary.

Return types must be JSON-serializable. `u128` looks fine but overflows JSON's number range — use `u64`. This is a real trap. See `FiredResponse::latency_ms`.

`#[serde(skip)]` on struct fields drops the field for **all** serde targets, including Tauri's IPC serializer. If you need runtime-only fields on a struct that also crosses IPC, use `#[serde(default, skip_serializing_if = "String::is_empty")]` and strip in the writer function instead.

## Vault

Secrets live in `vault.age`, written using [age](https://age-encryption.org/) with a passphrase-derived key.

- Password lives in memory as `Arc<Mutex<Option<SecretString>>>` for the session — never persisted.
- Cache lives alongside password: `Option<VaultData>`. Populated on first read, invalidated on lock.
- Every write re-encrypts and rewrites the whole file (there's ~10 secrets, atomicity beats performance here).

## Curl parser

`backend/src/curl.rs`:

1. `tokenize(input)` — shell-like tokenizer that respects `'…'`, `"…"`, `\` line continuations, and escape sequences inside double-quoted strings. Not a full shell parser — handles the shape people actually paste.
2. `parse_curl(input)` — walks tokens, extracts flags into a Request. Infers `POST` if `-d` present without `-X`. Sets body kind = `json` if `--json` flag or Content-Type header matches. Ignores flags that don't affect the request semantics (`-i`, `-s`, `-v`, `--compressed`, etc.).

Not implemented: `-F/--form` (multipart), `-b/--cookie`, `-u/--user` (silently dropped, not applied).

## Adding a new Tauri command

1. Add fn in `backend/src/lib.rs` with `#[tauri::command]` attr.
2. Register it in the `invoke_handler` list in `run()`.
3. Declare the wrapper in `frontend/api.rs`, for example `command!(set_history_enabled(enabled: bool) -> ());`.
4. Call from a component via `spawn(async move { api::my_command(…).await })`.

## Adding a new UI feature

The main workspace lives in `frontend/app/mod.rs`. Signals live at the top of `App()`. Modals are their own `#[component]`s with an `on_close: EventHandler<()>` prop that reloads the collection. Both notebook surfaces use `frontend/notes/mod.rs` and the editor script in `assets/notes/note-editor.js`.

For anything performance-sensitive (long lists), extract into a component with `PartialEq`-cheap props (Signals, primitives) so Dioxus can prop-eq skip re-renders.

## Verification

CI runs `cargo fmt --all -- --check`, backend tests, and native/WASM checks and
Clippy with warnings denied. Run the backend tests with
`cargo test --manifest-path backend/Cargo.toml`. Note-storage tests use temporary
directories to check reminder preservation and one-time task migration without
touching personal data. Editor and rendered-UI smoke checks cover line identity,
reminder scheduling, expiry, completion, and returning to a due line.

## What's *not* here (and why)

- No Node / no npm. Rust → WASM through the Dioxus CLI.
- No CSS framework, no component library. Shared theme tokens and hand-written styles.

The design bias throughout is **cost the feature honestly** — every abstraction, dependency, or config option is one more thing to explain, break, and remove later.

## Consumer workflow invariants

- `http::prepare` is shared by execution and cURL export. Desktop execution receives a current editor snapshot; it never waits for autosave or reads an older collection snapshot.
- Saved requests autosave after a quiet edit; explicit Save flushes immediately. Temporary drafts can execute without a filename, environment, or vault. Literal credential drafts are not written to workspace preferences.
- `credentials.rs` moves recognized credential values into the encrypted vault and replaces saved values with request references. Unknown sensitive data in bodies/custom fields still requires user care.
- `loader.rs` applies known-field changes through a lossless YAML syntax tree, retaining unknown fields, examples, and unrelated comments. Runtime revisions detect external edits. Saves use synchronized temporary files and atomic replacement.
- `recovery.rs` moves deleted request/environment files into collection-local recovery storage and refuses conflicting restores. Notebook Undo remains independent and unchanged.
- Response history records environment, destination, method, and time. It redacts known credentials, remains unencrypted, and can be disabled. Request display-name changes preserve file identity and history.
- Desktop executions have individual cancellation IDs, a 30-second timeout, and a 5 MB response preview limit. Existing responses remain visible while another request runs.
- `workspace.rs` stores local selection/preferences and exports collection/notebook backups. `HITR_DATA_DIR` isolates all application storage for desktop verification.
