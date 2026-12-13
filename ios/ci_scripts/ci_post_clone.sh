#!/bin/sh
# Xcode Cloud runs this after cloning, before it resolves packages and builds.
# The Xcode project is not committed: it is generated here from project.yml.
#
# The team comes from project.yml; set GX_BUNDLE_ID (and GX_TEAM_ID for another team) as
# environment variables of the Xcode Cloud workflow, the same values you used on your Mac,
# and an App Store Connect API key (ASC_*, see scripts/register-ids.py) as secrets. A build started by a
# tag like v0.3.1 gets version 0.3.1; every build gets Xcode Cloud's build number.
set -eu
export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1
command -v xcodegen >/dev/null || brew install xcodegen
# SwiftTerm runs a build plugin, which Xcode refuses until someone trusts it; Xcode Cloud
# has no one to click "Trust". (The key's spelling is Xcode's own.)
defaults write com.apple.dt.Xcode IDESkipPackagePluginFingerprintValidatation -bool YES

cd "$CI_PRIMARY_REPOSITORY_PATH/ios"
version=""
case "${CI_TAG:-}" in
  v[0-9]*) version="${CI_TAG#v}"; version="${version%%-*}" ;;  # App Store versions are plain x.y.z
esac
GX_VERSION="${version:-${GX_VERSION:-}}" GX_BUILD_NUMBER="${CI_BUILD_NUMBER:-1}" ./scripts/generate.sh

# Automatic signing here does not register new bundle identifiers or capabilities (the
# AutoFill extension); with ASC_KEY_ID, ASC_ISSUER_ID and ASC_PRIVATE_KEY set as secret
# environment variables of the workflow, this registers them before the archive.
python3 ./scripts/register-ids.py

# Xcode Cloud builds with automatic package resolution turned off: generate.sh copies
# ios/Package.resolved into the project, and the packages are fetched from it here.
xcodebuild -resolvePackageDependencies -project GenesisX.xcodeproj -scheme GenesisX
