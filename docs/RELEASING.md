# Releasing Hitr

The existing GitHub Actions release workflow builds the Apple Silicon macOS package when a version tag is pushed. It uploads the DMG, updater archive, signature, and manifest to a draft release, verifies the uploaded assets, then publishes the release.

This release retains the existing ad-hoc macOS build. No Apple account, signing certificate, or notarization setup has been added. First launch may require macOS approval.

## Prepare a release

1. Run the checks in [development](DEVELOPMENT.md).
2. Update the version in both Cargo manifests, `Cargo.lock`, and `src-tauri/tauri.conf.json`.
3. Add release notes to [CHANGELOG.md](../CHANGELOG.md).
4. Push the checked changes to `main`, then push the matching `v<version>` tag.
5. Verify the release workflow and downloadable assets before announcing the release.

The existing updater key remains a repository secret. Keep it unchanged so installed clients can continue verifying updates.

Before release, check the floating notes launch, reminders and tasks, a public API request, environment management, history, and the Dock icon using the packaged app.

Verify that `Contents/Resources/LICENSE` and `Contents/Resources/THIRD_PARTY_NOTICES.md` are included in the macOS app. Current Hitr terms restrict resale; earlier MIT-licensed code and third-party dependencies retain their original terms.
