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

| `TAURI_SIGNING_PRIVATE_KEY` | the update signing key (step 4) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |

None of these goes in the repository or a log. To rotate one, replace the secret; revoke the old key or certificate at Apple.

4. **Update key.** Corral checks an update's signature against a public key built into the app, so updates need a key pair of their own:
   - On your Mac: `pnpm tauri signer generate -w ~/.tauri/corral-updates.key` (from `apps/desktop`), with a strong password.
   - Put the private key's text and its password in the `release` environment as the two secrets above.
   - Put the public key, `~/.tauri/corral-updates.key.pub`, in `apps/desktop/src-tauri/tauri.conf.json` as `plugins.updater.pubkey`, in a pull request. It isn't secret.
   - Keep a copy of the private key somewhere safe, such as your password manager. **Losing it means no copy of Corral can update again**: everyone would have to download the next release by hand.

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
5. **Read the draft release** it makes, with `Corral-<version>-macos-arm64.dmg`, the same app as a `.zip`, the update archive (`.app.tar.gz`) and its signature (`.sig`), and `SHA256SUMS`. Then publish it.
6. **Publishing points the updates at it** (`.github/workflows/publish-updates.yml`, below). Then download the run's `website-updates` artifact and put its files in studioacas.com/corral/updates/.

A beta is a tag with a pre-release part, such as `v0.2.0-beta.1` (with the same version in `tauri.conf.json`). Its draft is marked pre-release; publishing it offers it only to those with beta updates on.

## What the workflow checks before drafting

Any one of these failing stops the release:
- The signature verifies (`codesign --verify --deep --strict`).
- It's a **Developer ID Application** signature from `APPLE_TEAM_ID`.
- The hardened runtime is on, and there's no `get-task-allow`.
- Gatekeeper accepts the app (`spctl`).
- The app and the disk image both carry a notarization ticket.
- The app holds `Metadata.appintents` (Shortcuts) and `CorralGlass.metallib` (the corral's glass).
- It isn't the e2e build (`scripts/ci/no_e2e_in_release.sh`).
- `tauri.conf.json` has the update public key, and the release environment the private one.
- The update archive holds only `Corral.app`, signed by `APPLE_TEAM_ID` and notarized.

## Updates

Decided 2026-12-03 (M8 item 2):
- Corral checks on launch and once a day, and asks before installing: the main window's **Updates** section shows what's out, with **Update and restart**.
- It never restarts while an agent is working. The button waits, and says how many are.
- It reads GitHub's feed first, and studioacas.com/corral/updates when GitHub can't be reached.
- **Get beta updates**, a switch in that section, adds betas. Turning it off doesn't go back a version; it waits for the next release.
- Every update's signature is checked against the public key built into the app before it's installed. A build without that key, such as `just dev`, never checks.

The feeds, in Tauri's format, one per channel:

| Feed | GitHub (read first) | Website (read second) |
|---|---|---|
| stable | `https://github.com/acaspx/Corral-howdy/releases/download/updates/stable.json` | `https://studioacas.com/corral/updates/stable.json` |
| beta | `.../updates/beta.json` | `https://studioacas.com/corral/updates/beta.json` |

The GitHub feeds are assets of a release tagged `updates`, which isn't a release to download; `publish-updates.yml` makes it the first time. When a release is published, that workflow:
- checks the tag is a version, and that only a version with a pre-release part is marked pre-release;
- builds `corral-update-feeds` from the published tag and runs it on the feeds as they stand: a release goes to the stable feed, and to the beta feed when it's newer than the beta there; a beta goes to the beta feed only. A release older than its feed, or a damaged feed, stops it before anything changes;
- uploads the GitHub feeds to the `updates` release, and keeps the website feeds, with the archive and its signature, as the run's `website-updates` artifact.

To take an update back, publish a newer version. A feed never goes back a version, so editing it by hand to an older one is refused the next time.

## Not yet

- **Website feeds by themselves:** studioacas.com is updated by hand from the `website-updates` artifact. Until it is, the website feeds lag, which only matters when GitHub can't be reached.
- **Homebrew cask and SBOM** (M8 item 3).
- **Intel Macs:** the build is Apple silicon only, as macOS 26 Macs mostly are. A universal build can come later if it's needed.
