#!/usr/bin/env bash
# The voice eval (M6's exit, TP-VOICE-06; ADR-018): word error rate ≤ 5% on the command phrase set,
# with Apple's on-device speech engine. Run it on a real Mac: the engine doesn't run on a virtual
# machine, GitHub's hosted macOS runners included. The first run downloads Apple's English speech
# model, the one push-to-talk uses.
#
#     native/CorralNative/Support/voice-eval.sh
#
# Exits non-zero over 5%, or when anything fails: a check that can't run fails.
set -euo pipefail

package="$(cd "$(dirname "$0")/.." && pwd)"
build="$package/.build/voice-eval"

cd "$package"
xcodebuild build -quiet -scheme CorralVoiceEval -destination 'platform=macOS' -derivedDataPath "$build"

# The engine keeps its models per app, so the tool runs from inside an app bundle.
app="$build/CorralVoiceEval.app"
mkdir -p "$app/Contents/MacOS"
cp "$build/Build/Products/Debug/CorralVoiceEval" "$app/Contents/MacOS/"
cp "$package/Support/CorralVoiceEval-Info.plist" "$app/Contents/Info.plist"

"$app/Contents/MacOS/CorralVoiceEval" "$package/Fixtures/voice/command-phrases.txt"
