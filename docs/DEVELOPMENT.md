# Development

Install Rust, the `wasm32-unknown-unknown` target, Dioxus CLI 0.7.9, and Tauri CLI 2.

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --version 0.7.9 --locked
cargo install tauri-cli --version '^2.0.0' --locked
cargo tauri dev
```

Run the same checks as CI before a release or push:

```sh
cargo fmt --all -- --check
cargo check --manifest-path backend/Cargo.toml
cargo check --target wasm32-unknown-unknown
cargo test --manifest-path backend/Cargo.toml
cargo test -p hitr-ui
cargo clippy --manifest-path backend/Cargo.toml -- -D warnings
cargo clippy --target wasm32-unknown-unknown -- -D warnings
```

Note HTML, appearance, focus and keyboard regression checks use Node.js 22 and a development-only DOM implementation, installed outside the repository:

```sh
npm install --prefix /tmp/hitr-note-tests --no-save --package-lock=false --ignore-scripts jsdom@26.1.0
NODE_PATH=/tmp/hitr-note-tests/node_modules node --test tests/*.test.cjs
```

`assets/icons/icon.svg` is the editable icon source. Regenerate bundled icons with `cargo tauri icon assets/icons/icon.svg`. Keep its background opaque and full-bleed; the operating system supplies icon corner treatment.

For isolated desktop verification, set `HITR_DATA_DIR` to a disposable absolute directory before starting Hitr. It isolates notes, preferences, vault, and the default collection. Do not point it at a real notebook when exercising deletion or recovery.

See [architecture](../ARCHITECTURE.md) for the native/UI split and [release setup](RELEASING.md) for the existing release process.
