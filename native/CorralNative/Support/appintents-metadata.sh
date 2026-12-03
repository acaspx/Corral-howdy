#!/usr/bin/env bash
# Shortcuts' metadata step (M7 item 5; Spike S7, docs/spikes/S7-app-intents.md). Xcode runs this
# for apps it builds; Tauri doesn't, so the bundle step runs this (tauri.conf.json,
# beforeBundleCommand). It turns what a release build left behind (the compiler's App Intents
# constants in Support/, the linker's record of the frameworks the app uses in .build/appintents) into
# .build/appintents/Metadata.appintents, which the bundle copies into Contents/Resources. macOS
# then lists Corral's actions in Shortcuts, if the app is signed with a Team ID.
#
#     native/CorralNative/Support/appintents-metadata.sh
#
# Fails when anything is missing or the tool writes no actions: a bundle without them would
# quietly have no Shortcuts.
set -euo pipefail

package="$(cd "$(dirname "$0")/.." && pwd)"
work="$package/.build/appintents"
mkdir -p "$work"
constants="$package/Support/CorralNative.swiftconstvalues"
record="$work/Corral.dependency_info.dat"
out="$work/Metadata.appintents"

for needed in "$constants" "$record"; do
  if [ ! -s "$needed" ]; then
    echo "appintents-metadata: $needed is missing; build Corral in release first (tauri build)" >&2
    exit 1
  fi
done

sdk="$(xcrun --sdk macosx --show-sdk-path)"
toolchain="$(cd "$(dirname "$(xcrun --find swiftc)")/../.." && pwd)"
xcode="$(xcodebuild -version | awk '/Build version/ {print $3}')"
arch="${TAURI_ENV_ARCH:-$(uname -m)}"
case "$arch" in
  aarch64 | arm64) arch=arm64 ;;
  x86_64) ;;
  *) echo "appintents-metadata: unknown architecture $arch" >&2; exit 1 ;;
esac

find "$package/Sources/CorralNative" -name '*.swift' | sort > "$work/CorralNative.SwiftFileList"
echo "$constants" > "$work/CorralNative.SwiftConstValuesFileList"
: > "$work/DependencyMetadataFileList"
: > "$work/DependencyStaticMetadataFileList"
rm -rf "$out"

xcrun appintentsmetadataprocessor \
  --toolchain-dir "$toolchain" \
  --module-name CorralNative \
  --sdk-root "$sdk" \
  --xcode-version "$xcode" \
  --platform-family macOS \
  --deployment-target 26.0 \
  --target-triple "$arch-apple-macos26.0" \
  --output "$work" \
  --dependency-file "$record" \
  --force \
  --stringsdata-file "$work/ExtractedAppShortcutsMetadata.stringsdata" \
  --source-file-list "$work/CorralNative.SwiftFileList" \
  --metadata-file-list "$work/DependencyMetadataFileList" \
  --static-metadata-file-list "$work/DependencyStaticMetadataFileList" \
  --swift-const-vals-list "$work/CorralNative.SwiftConstValuesFileList" \
  --deployment-aware-processing \
  --validate-assistant-intents \
  --no-app-shortcuts-localization

actions="$out/extract.actionsdata"
for action in OpenCorralIntent StopAllAgentsIntent GetAgentStatusIntent; do
  if ! grep -q "\"$action\"" "$actions" 2>/dev/null; then
    echo "appintents-metadata: $action isn't in $actions" >&2
    exit 1
  fi
done
echo "appintents-metadata: Corral's Shortcuts actions are in $out"
