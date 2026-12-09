#!/bin/sh
# Xcode Cloud runs this after each xcodebuild. For a build headed to TestFlight, it
# writes the latest commit subjects as the "What to Test" notes testers see.
set -eu
if [ -n "${CI_APP_STORE_SIGNED_APP_PATH:-}" ] && [ -d "$CI_APP_STORE_SIGNED_APP_PATH" ]; then
  notes="$CI_PRIMARY_REPOSITORY_PATH/ios/TestFlight"
  mkdir -p "$notes"
  git -C "$CI_PRIMARY_REPOSITORY_PATH" fetch --deepen 5 >/dev/null 2>&1 || true
  git -C "$CI_PRIMARY_REPOSITORY_PATH" log -5 --pretty=format:"- %s" -- ios > "$notes/WhatToTest.en-US.txt"
  cp "$notes/WhatToTest.en-US.txt" "$notes/WhatToTest.ko.txt"
fi
