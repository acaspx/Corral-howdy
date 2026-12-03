# Spike S7: Can Corral offer Shortcuts actions when Tauri, not Xcode, builds the app?

Status: Findings v1 · Run 2026-12-02 on the owner's Mac (macOS 26.6.2, Xcode 26.5, Swift 6.3.2)
Feeds: [03-build-plan.md](../03-build-plan.md) M7 item 5, M8 item 1 (signing)

## The question

Shortcuts, Spotlight and Siri find an app's actions (App Intents) through a `Metadata.appintents` folder in the app bundle. Xcode makes it at build time with an "Extract App Intents Metadata" step. Corral's bundle is made by Tauri from a Rust binary that links CorralNative as a static library, so nothing runs that step. Can it be run by hand, and will macOS accept the result?

## Short answer

**Yes, with two conditions:**

1. **The build does by hand what Xcode does.**
   - The Swift compiler emits the App Intents types' constant values: `-emit-const-values-path`, plus `-const-gather-protocols-file` listing the App Intents protocols.
   - The linker writes its dependency record: `-dependency_info`.
   - Apple's `appintentsmetadataprocessor` turns those into `Metadata.appintents`.
   - Without the linker's record, the tool exits 0 but writes nothing ("No AppIntents.framework dependency found").
2. **The app is signed with a Team ID.** `linkd`, the daemon behind App Intents, indexes an ad hoc–signed app's metadata. But it refuses the running app's connection: "Not a platform binary, checking teamId... Rejecting invalid client due to requiresValidatedBundle". An Apple Development certificate is enough on the developer's Mac. Shipped builds need Developer ID (M8 item 1).

## What was tried

A tiny app (one intent with a `String` parameter, one App Shortcut) built with `swiftc`, outside Xcode:

| Step | Result |
|---|---|
| `swiftc -wmo -emit-const-values-path … -Xfrontend -const-gather-protocols-file …` | ✅ `.swiftconstvalues` lists the intent and the shortcut provider |
| `appintentsmetadataprocessor` without the linker's record | ⚠️ exit 0, "Metadata extraction skipped. No AppIntents.framework dependency found" |
| The same with `-Xlinker -dependency_info` | ✅ `Metadata.appintents/extract.actionsdata` with the action, its parameter and the App Shortcut phrase |
| Signed ad hoc, registered with `lsregister` | ⚠️ `linkd` indexed the metadata, but rejected the app's connection (no Team ID); the action didn't show |
| Signed with an Apple Development certificate | ✅ the action appears in the Shortcuts editor, runs, and its answer comes back from the app |

The flags the tool accepts in Xcode 26.5 (`--help`) don't include `--binary-file`, `--bundle-identifier` or `--compile-time-extraction`, which older Xcode logs show.

## Decisions (2026-12-02)

- **The actions:** Open Corral, Stop all agents and Get an agent's status. None starts a task. Giving an agent a task from Shortcuts is out for now; if it's added, it asks each time before the task starts.
- **The build:**
  - A release build of CorralNative emits the constants (`Package.swift`, release only).
  - `build.rs` asks the linker for its record.
  - Tauri's `beforeBundleCommand` runs `native/CorralNative/Support/appintents-metadata.sh`. The script fails if the three actions aren't in the result.
  - The bundle copies `Metadata.appintents` into `Contents/Resources`.
- **Where it works:** only in a signed, bundled build. `just dev` runs Corral without a bundle, and its ad hoc signature has no Team ID.

## Risks still open

- SwiftPM's release build of CorralNative with `-emit-const-values-path` hasn't run yet. The nightly UI workflow's release bundle is its first run, and the metadata step fails that build if the constants are missing.
- The intents live in a static library inside a Rust binary. The test app had them in its main module. The runtime finds them by mangled type name, and `CorralBridge.start` references the shortcut provider so its types are linked in.
