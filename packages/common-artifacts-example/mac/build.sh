#!/bin/sh
# Builds "Common Artifacts.app" into .build. Open it with: open ".build/Common Artifacts.app"
set -eu
cd "$(dirname "$0")"
configuration="${1:-release}"
swift build -c "$configuration"
app=".build/Common Artifacts.app"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/Info.plist"
cp "$(swift build -c "$configuration" --show-bin-path)/CommonArtifacts" "$app/Contents/MacOS/CommonArtifacts"
codesign --force --sign - "$app"
echo "Built $(pwd)/$app"
