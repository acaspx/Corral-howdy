# 08 · Releasing Corral

Decided 2026-12-03 (M8 item 1):
- Corral is given away free as a download.
- It's signed with the owner's **personal** Apple Developer Program membership: Developer ID as Anton Castro, Team ID `66X6Y8P7K9`.
- It's notarized with an **App Store Connect API key**.
- A **version tag**, once a code owner approves the `release` environment, builds it and drafts a GitHub Release. Nothing is public until the draft is published.

The Mac App Store isn't used for now. Its sandbox makes a child process inherit the app's sandbox, so Claude Code's adapter and MCP servers started with `npx` and the like wouldn't run. An App Store version would have to drop those, and is a later decision.

The workflow is `.github/workflows/release.yml`. Signing also makes Corral's Shortcuts actions work on any Mac: macOS refuses an app whose signature has no Team ID ([Spike S7](spikes/S7-app-intents.md)).

## Moving to an organization later

Apple can convert an individual membership to an organization one (Studio ACAS would need to be a registered company with a D-U-N-S number). Ask Apple whether the Team ID stays the same before relying on it. A new Team ID would change the signature and Keychain access, and every user would have to re-enter their keys (ADR-001).

## One-time setup

1. **Developer ID certificate.**
   - In Xcode: Settings > Accounts, select the team, then Manage Certificates > + > **Developer ID Application**.
   - In Keychain Access, export it with its private key as a `.p12`, with a strong password.
   - `base64 -i DeveloperID.p12 | pbcopy` copies it for the secret below. Then delete the `.p12` file.
2. **Notary key.**
   - In App Store Connect: Users and Access > Integrations > App Store Connect API > Team Keys, then **+**, with the **Developer** role.
   - Note the **Key ID** and the **Issuer ID**.
   - Download the `.p8`: Apple offers the download only once.
3. **The `release` environment** (GitHub: Settings > Environments > New environment, named `release`):
   - Required reviewers: `acaspx`.
   - Deployment branches and tags: **Selected**, with the tag rule `v*`.
   - Environment secrets:

| Secret | What it is |
|---|---|
| `APPLE_CERTIFICATE` | the base64 of the `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | its password |
| `APPLE_SIGNING_IDENTITY` | the certificate's name, e.g. `Developer ID Application: Anton Castro (66X6Y8P7K9)` (`security find-identity -v -p codesigning` lists it) |
| `APPLE_TEAM_ID` | `66X6Y8P7K9` |
| `APPLE_API_KEY_ID` | the notary key's Key ID |
| `APPLE_API_ISSUER` | its Issuer ID |
| `APPLE_API_KEY_P8` | the whole text of the `.p8`, including its BEGIN and END lines |

None of these goes in the repository or a log. To rotate one, replace the secret; revoke the old key or certificate at Apple.

## Cutting a release

1. **Set the version.** Set it in `apps/desktop/src-tauri/tauri.conf.json` and in the workspace `Cargo.toml`, in a pull request. The root `Cargo.toml` is protected, so that pull request needs your review.
2. **Tag it.** Once that's merged, from an up-to-date `main`: `git tag v0.1.0` and `git push origin v0.1.0`.
3. **Approve it.** In GitHub Actions, approve the `release` run when it asks.
4. **The workflow then:**
   - checks the tag matches the app's version;
   - builds with the shader and the Shortcuts metadata;
   - signs with the hardened runtime and `Entitlements.plist` (the microphone, for push-to-talk, and nothing else);
   - notarizes and staples both the app and the disk image;
   - checks the result.
5. **Read the draft release** it makes, with `Corral-<version>-macos-arm64.dmg`, the same app as a `.zip`, and `SHA256SUMS`. Then publish it.

## What the workflow checks before drafting

Any one of these failing stops the release:
- The signature verifies (`codesign --verify --deep --strict`).
- It's a **Developer ID Application** signature from `APPLE_TEAM_ID`.
- The hardened runtime is on, and there's no `get-task-allow`.
- Gatekeeper accepts the app (`spctl`).
- The app and the disk image both carry a notarization ticket.
- The app holds `Metadata.appintents` (Shortcuts) and `CorralGlass.metallib` (the corral's glass).
- It isn't the e2e build (`scripts/ci/no_e2e_in_release.sh`).

## Not yet

- **Auto-update** (M8 item 2): Tauri's updater with a signing key of its own, and a beta channel.
- **Homebrew cask and SBOM** (M8 item 3).
- **Intel Macs:** the build is Apple silicon only, as macOS 26 Macs mostly are. A universal build can come later if it's needed.
