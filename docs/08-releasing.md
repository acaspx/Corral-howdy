# 08 · Releasing Corral

Decided 2026-12-03 (M8 item 1):
- Corral is given away free as a download.
- It's signed with Custoria Labs' Apple Developer Program membership (changed 2026-12-14; the owner is its Account Holder): Developer ID Application "Custorialabs", Team ID `Y4G4NF5SBX`.
- It's notarized with an **App Store Connect API key**.
- A **version tag**, once a code owner approves the `release` environment, builds it and drafts a GitHub Release. Nothing is public until the draft is published.

The Mac App Store isn't used for now. Its sandbox makes a child process inherit the app's sandbox, so Claude Code's adapter and MCP servers started with `npx` and the like wouldn't run. An App Store version would have to drop those, and is a later decision.

The workflow is `.github/workflows/release.yml`. Signing also makes Corral's Shortcuts actions work on any Mac: macOS refuses an app whose signature has no Team ID ([Spike S7](spikes/S7-app-intents.md)).

## Changing the team later

A new Team ID changes the signature and Keychain access, so every user would have to re-enter their keys (ADR-001). Keep the release on team `Y4G4NF5SBX` unless that's worth it.

## One-time setup

1. **Developer ID certificate.** Only the Account Holder can make one. Xcode may show the Account Holder as Admin and refuse, so use the website:
   - Make a key and a signing request in a new folder with `/usr/bin/openssl genrsa` and `/usr/bin/openssl req`. Use `/usr/bin/openssl`: Homebrew's OpenSSL 3 writes `.p12` files macOS can't import.
   - developer.apple.com > Certificates > **+** > **Developer ID Application**, upload the request, and download the `.cer`.
   - Convert it: `/usr/bin/openssl x509 -inform DER` to a `.pem`, then `/usr/bin/openssl pkcs12 -export` with the key, to `DeveloperID.p12` with a strong password.
   - `base64 -i DeveloperID.p12 | pbcopy` copies it for the secret below. Then delete the folder.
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
| `APPLE_SIGNING_IDENTITY` | the certificate's name, `Developer ID Application: Custorialabs (Y4G4NF5SBX)`; check it against the certificate's subject (`/usr/bin/openssl x509 -noout -subject`) |
| `APPLE_TEAM_ID` | `Y4G4NF5SBX` |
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
5. **Homebrew tap.**
   - Create a public repository named `acaspx/homebrew-corral`. It can start empty; the first release writes `Casks/corral.rb`.
   - Make a fine-grained personal access token (GitHub: Settings > Developer settings > Fine-grained tokens): repository access **Only select repositories**, `acaspx/homebrew-corral`; permission **Contents: Read and write**, and nothing else. The longest expiry GitHub allows is a year; note when it runs out.
   - Create a `homebrew` environment: no reviewers (it runs once a release is published, which you've already approved), deployment branches and tags **Selected** with the tag rule `v*`, and the token as its secret `HOMEBREW_TAP_TOKEN`.
   - When the token expires, the cask step fails and says so; make a new one and replace the secret.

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
5. **Read the draft release** it makes, with `Corral-<version>-macos-arm64.dmg`, the same app as a `.zip`, the update archive (`.app.tar.gz`) and its signature (`.sig`), the SBOM (`.sbom.cdx.json`), and `SHA256SUMS`. Then publish it.
6. **Publishing points the updates at it** (`.github/workflows/publish-updates.yml`, below), and for a release rewrites the Homebrew cask. Then download the run's `website-updates` artifact and put its files in studioacas.com/corral/updates/.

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
- The SBOM lists Corral's dependencies from both lockfiles.
- The disk image, zip and update archive carry attestations from `release.yml` for this tag, and the disk image one for its SBOM (`gh attestation verify`, as below).

## Homebrew

Decided 2026-12-03 (M8 item 3): Corral's cask lives in its own tap, `acaspx/homebrew-corral`, so installing is one command:

```
brew install --cask acaspx/corral/corral
```

- It installs the notarized disk image from the GitHub release, after checking its SHA-256.
- Only releases go in it, never betas; beta updates are a setting inside Corral.
- It says `auto_updates true`: Corral updates itself, so `brew upgrade` leaves it alone unless run with `--greedy`.
- It needs macOS 26 on Apple silicon.
- `brew uninstall --zap --cask corral` also deletes Corral's settings, store and caches. The keys stay in the Keychain, under Corral's entries, until you delete them in Keychain Access.

When a release is published, `publish-updates.yml` checks the disk image against `SHA256SUMS`, builds `corral-cask` from the tag, and writes `Casks/corral.rb` in the tap. A release older than the cask, or a damaged cask, stops it. The cask is written whole each time, so an edit made in the tap lasts only until the next release.

Homebrew's own catalog (`brew install --cask corral`, with no tap) takes apps once they're well known. That's a later step.

## Checking a download

Each release has an SBOM, `Corral-<version>-macos-arm64.sbom.cdx.json` (CycloneDX). It lists every package in `Cargo.lock` and `pnpm-lock.yaml`, build and test tools included.

GitHub keeps signed attestations that `release.yml` built the disk image, the zip and the update archive from the release's tag, and that the SBOM belongs to the disk image. Anyone can check them:

```
gh attestation verify Corral-0.2.0-macos-arm64.dmg --repo acaspx/Corral-howdy
gh attestation verify Corral-0.2.0-macos-arm64.dmg --repo acaspx/Corral-howdy --predicate-type https://cyclonedx.org/bom
```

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

## The release candidate

v1.0 starts as `v1.0.0-rc.1`, a beta: it's offered only to those with beta updates on, and it never touches the Homebrew cask. That makes it the first real run of everything above, before anyone installs it by default.

**What it needs from you first:**
- The update key (One-time setup, step 4): the public key in a pull request, and the private key and its password in the `release` environment.
- The `release` environment and its Apple secrets (steps 1–3), if they aren't in yet.

The tap (step 5) isn't needed until v1.0 itself, since only a release writes the cask. Pages isn't needed to cut it, but the docs workflow fails on every push to `main` until it's on, and the checklist below wants a week of green.

**Cutting it:**
1. In one pull request: the public key as `plugins.updater.pubkey`, and the version `1.0.0-rc.1` in `apps/desktop/src-tauri/tauri.conf.json` and the workspace `Cargo.toml`.
2. Tag `v1.0.0-rc.1`, approve the run, read the draft and publish it. It's marked pre-release.
3. On a clean Mac (a new user account will do), install it from the disk image. It must open without a Gatekeeper warning, and `spctl -a -vv /Applications/Corral.app` must name your Developer ID.
4. Turn on **Get beta updates**, then cut `v1.0.0-rc.2` the same way. The rc.1 install must offer it, install it, and check its signature. Tampering with the archive must make it refuse: test that with a copy of the feed pointing at an archive with one byte changed.
5. The 72-hour soak (M8 item 6): five or more agents across three or more providers, used for real work, with no P0 or P1 bugs.

**The v1.0 checklist** ([04-test-plan.md](04-test-plan.md), section 9), where each item stood on 2026-12-08:

| Item | Status |
|---|---|
| PR gates and nightly suites green for 7 days | Not yet. The UI nightly's J0 failed every night from the welcome flow (#210) to 2026-12-08: the test looked for the agent choices as plain buttons, and they're toggles. The docs workflow fails until Pages is on. The rest of `main` is green, apart from runs cancelled for lack of a macOS runner. The week starts once both are fixed. |
| EV-SAFE gate 100%; the full eval suite at or above every target | The EV-SAFE gate passes in full, on the fake and on Claude's wire. Not yet: EV-COST-04 and 05 need provider keys, and EV-UX-02 (how often a benign task's checkpoint was worth asking) isn't measured. |
| Fuzz targets an hour each, no findings | FZ-01 on 2026-12-01. FZ-02 not yet: two runs on 2026-12-08 found nothing (about 470,000 inputs in 20 minutes, then 290,000 in 11), but each stopped when the cloud workspace restarted. It needs an unbroken hour on your Mac, using the command in `crates/corral-tools/fuzz/README.md`. |
| Performance budgets on the oldest supported Mac (M1, 8 GB) | Not yet. The nightly measures on a hosted runner; this needs your M1, or one like it. |
| Threat model reviewed by the owner; every T-row has a passing check | Waiting on your sign-off of [09-security-review.md](09-security-review.md). Open items 1–3, 5–7 and 9 are done; 4 (EV-COST-04/05) and 8 (EV-UX-02) remain. |
| Signed, notarized, updater signature verified on a clean machine | After rc.1 and rc.2, by hand (steps 3 and 4 above). |
| SBOM and attestations attached | The workflow attaches and checks them; rc.1 is their first real run. |
| 72-hour soak, at least 5 agents and 3 providers, no P0/P1 | After rc.1. |

## Not yet

- **Website feeds by themselves:** studioacas.com is updated by hand from the `website-updates` artifact. Until it is, the website feeds lag, which only matters when GitHub can't be reached.
- **An SBOM of only what ships:** the SBOM reads the lockfiles, so it also lists build and test tools. One drawn from the built app would list fewer.
- **Intel Macs:** the build is Apple silicon only, as macOS 26 Macs mostly are. A universal build can come later if it's needed.
