#!/bin/sh
# Generates GenesisX.xcodeproj from project.yml. Needs XcodeGen (brew install xcodegen).
# Used on your Mac, by GitHub Actions and by Xcode Cloud (ci_scripts/ci_post_clone.sh).
#
# Optional settings, so your account details need not be committed:
#   GX_TEAM_ID       Apple Developer team ID used for signing (default: DEVELOPMENT_TEAM in project.yml)
#   GX_BUNDLE_ID     the app's bundle identifier (default io.genesisx.app); UI tests add .uitests
#   GX_VERSION       version shown to users, e.g. 0.3.1 (default: MARKETING_VERSION in project.yml)
#   GX_BUILD_NUMBER  build number, which must grow for every TestFlight upload (default 1)
#   GX_PASSKEY_DOMAINS  servers whose passkeys the app uses with the system's sheet, e.g.
#                    "gx.example.com" (space-separated). Each must serve this app in
#                    /.well-known/apple-app-site-association: set GX_IOS_APP_IDS on the server
#                    to TEAMID.<bundle id>. Other servers use passkeys through a browser sheet.
set -eu
cd "$(dirname "$0")/.."
spec=.project.gen.yml
trap 'rm -f "$spec"' EXIT
sed -e "s|DEVELOPMENT_TEAM: \"\(.*\)\"|DEVELOPMENT_TEAM: \"${GX_TEAM_ID:-\1}\"|" \
    -e "s|io\.genesisx\.app|${GX_BUNDLE_ID:-io.genesisx.app}|" \
    -e "s|MARKETING_VERSION: \"\(.*\)\"|MARKETING_VERSION: \"${GX_VERSION:-\1}\"|" \
    -e "s|CURRENT_PROJECT_VERSION: \"1\"|CURRENT_PROJECT_VERSION: \"${GX_BUILD_NUMBER:-1}\"|" \
    project.yml > "$spec"
if [ -n "${GX_PASSKEY_DOMAINS:-}" ]; then
    domains=$(echo "$GX_PASSKEY_DOMAINS" | tr ',' ' ' | xargs)
    awk -v domains="$domains" '
        /GXPasskeyDomains: ""/ { sub(/""/, "\"" domains "\"") }
        /# GX_PASSKEY_DOMAINS \(scripts\/generate.sh\) adds webcredentials domains here\./ {
            print "        com.apple.developer.associated-domains:"
            n = split(domains, d, " ")
            for (i = 1; i <= n; i++) print "          - webcredentials:" d[i]
            next
        }
        { print }' "$spec" > "$spec.tmp"
    mv "$spec.tmp" "$spec"
fi
xcodegen generate --spec "$spec"

# The package versions the app builds with. Xcode Cloud resolves packages only from this
# file, and a generated project has none of its own. After changing a package in
# project.yml, update the packages in Xcode and copy the project's file back to ios/.
resolved=GenesisX.xcodeproj/project.xcworkspace/xcshareddata/swiftpm
mkdir -p "$resolved"
cp Package.resolved "$resolved/Package.resolved"
