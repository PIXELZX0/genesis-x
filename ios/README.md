# Genesis X for iPhone, iPad and Mac

A native SwiftUI client for a Genesis X control plane. It covers everything the web panel does: chat with agents (live events, steering, approvals, pictures, files from the Files app or the camera, files the agent sends, opened in Quick Look, earlier conversations), chat with people (team chats, direct and group chats, unread counts), agents and every one of their settings (harness, memory, skills, plugins, MCP, hooks, channels, evals, schedules, webhooks), computers with a terminal, a remote desktop, files, activity and snapshots, and the admin pages (members and teams, API keys, providers, plugins, email, nodes, audit log, updates). It speaks to the same HTTP and WebSocket API as the panel, so a server needs no changes beyond being 0.3.0 or later. Chats with people need 0.4.0 or later and attaching files needs 0.4.4 or later; on older servers those parts stay empty or report the server's error.

On iPad it uses a sidebar and split views; on iPhone, tabs. It follows the device language (English or Korean), and the account screen changes it.

The Mac app is the same code built natively for macOS 14 or later (not Mac Catalyst): one window with the iPad's sidebar and split views (design: `design/screens-ios/19-mac-chat.png`, `20-mac-computer.png`), a menu bar with an Account menu (switch server, sign out), Settings (⌘,) for the account and language, Return to send and Option-Return for a new line, and files dropped on the message box to attach them. It has no camera, and swiping to delete becomes a Delete item in the row's context menu.

## Layout

| Path | What |
| --- | --- |
| `project.yml` | XcodeGen spec: the iOS app (`GenesisX`), the Mac app (`GenesisXMac`), the UI tests and the packages |
| `App/` | The app, for both platforms: `Root/` (connect, sign-in, navigation), `Core/` (theme, state, shared views; `Platform.swift` holds what differs between iOS and macOS), `Screens/` |
| `GXKit/` | Swift package with the client, models, formatting and translations. Foundation only, so it builds and tests on Linux too |
| `UITests/` | UI tests that run on a simulator |
| `strings/` | Strings only the app uses; the rest come from the web panel |
| `scripts/gen-strings.mjs` | Builds GXKit's translation tables from `web/src/i18n` and `strings/` |
| `scripts/generate.sh` | Generates the Xcode project, with your team, bundle identifier and version |
| `ci_scripts/` | Scripts Xcode Cloud runs around its builds |

## Build and run

You need a Mac with Xcode 26 and [XcodeGen](https://github.com/yonaskolb/XcodeGen):

```bash
brew install xcodegen
ios/scripts/generate.sh && open ios/GenesisX.xcodeproj
```

Pick the GenesisX scheme and a simulator, then run. For the Mac app, pick the GenesisXMac scheme and My Mac. To install on your own iPhone or iPad, generate the project with a bundle identifier of your own. `project.yml` signs with the maintainer's team; another team sets `GX_TEAM_ID` as well, so it need not pick it again in Xcode after every generation (a free Apple ID works for personal devices):

```bash
GX_BUNDLE_ID=com.example.genesisx ios/scripts/generate.sh
```

The Mac app is signed the same way; it runs in the App Sandbox with outgoing network connections and the files you pick or drop. To keep a copy in Applications, choose Product › Archive with the GenesisXMac scheme, then Distribute App › Custom › Copy App (or Direct Distribution, with a paid membership, to notarize it for other Macs).

Your team ID is under Membership details at developer.apple.com, or in Xcode › Settings › Accounts. The script also takes `GX_VERSION` and `GX_BUILD_NUMBER`.

On first launch, enter your server's address (for example `https://gx.example.com` or `192.168.0.10:8080`) and sign in with your email and password, or with an API key from the panel's API keys page. The app keeps the session in the Keychain and remembers several servers.

Self-hosted servers often run on a LAN address or plain HTTP, so the app allows both. It warns you when a connection is not encrypted.

## Tests

```bash
# Models, client and translations: on macOS or Linux
cd ios/GXKit && swift test

# Also against a real server: a fresh database, a local node and the echo provider
# (see "Development" in the main README). The tests sign up their own users.
GX_LIVE_URL=http://127.0.0.1:18090 swift test

# The Mac app (it shares the iOS app's sources)
cd ios && xcodebuild build -project GenesisX.xcodeproj -scheme GenesisXMac \
  -destination 'generic/platform=macOS' CODE_SIGNING_ALLOWED=NO

# The app and its UI tests on a simulator
cd ios && xcodebuild test -project GenesisX.xcodeproj -scheme GenesisX \
  -destination 'platform=iOS Simulator,name=iPhone 17' CODE_SIGNING_ALLOWED=NO
```

The UI test that signs in runs only when you pass a server and an account: prefix the variables with `TEST_RUNNER_`, for example `TEST_RUNNER_GX_UI_SERVER=http://… TEST_RUNNER_GX_UI_EMAIL=… TEST_RUNNER_GX_UI_PASSWORD=… xcodebuild test …`.

CI (`.github/workflows/ios.yml`) runs the GXKit tests on Linux against a gx-server and gx-node built from the same commit, then builds the iOS and Mac apps without signing and runs the tests on an iPhone and an iPad simulator.

## Xcode Cloud

Xcode Cloud can build every push, run the tests on iPhone and iPad simulators and send tagged builds to TestFlight. It needs a paid Apple Developer Program membership. The Xcode project is generated, not committed: `ci_scripts/ci_post_clone.sh` installs XcodeGen, generates the project with your settings and resolves its packages before Xcode Cloud builds it. `ci_scripts/ci_post_xcodebuild.sh` writes the latest commit subjects as TestFlight's "What to Test" notes.

Set it up once:

1. In [App Store Connect](https://appstoreconnect.apple.com) › Apps, add an iOS app with your bundle identifier (register it under Certificates, Identifiers & Profiles first if it is not listed).
2. On your Mac, generate the project with the same team and bundle identifier, as above, and open it in Xcode 26.
3. Choose Product › Xcode Cloud › Create Workflow, select the GenesisX product and let Xcode Cloud access the GitHub repository (it installs an app on the repository).
4. Edit the workflow:
   - **Environment:** Xcode 26 and the latest macOS. Under Environment Variables add `GX_BUNDLE_ID` (and `GX_TEAM_ID` if you are not on the team in `project.yml`) with the values from step 2.
   - **Start conditions:** Branch Changes on `main` for checks, and Tag Changes on `v*` for releases. You can use two workflows: one that builds and tests every change, one that archives tags.
   - **Actions:** Test (scheme GenesisX, an iPhone and an iPad simulator) and Archive (iOS, deployment preparation TestFlight and App Store).
   - **Post-actions:** TestFlight Internal Testing, with your testers' group.
5. Save, then start a build (Product › Xcode Cloud › Start Build) or push.

Builds from a tag `vX.Y.Z` get that version (any `-beta.N` part is dropped, as the App Store needs plain numbers), and every build gets Xcode Cloud's build number, so uploads never collide. Xcode Cloud signs archives itself with your team's cloud-managed certificates. You do not need to export any certificate.

When you create the workflow, Xcode may warn that the project is not in the repository. That is expected here: the project is generated on Xcode Cloud after cloning.

Xcode Cloud resolves Swift packages only from a committed `Package.resolved`, so the package versions are pinned in `ios/Package.resolved` and `generate.sh` copies it into the project. After changing a package in `project.yml`, run File › Packages › Update to Latest Package Versions in Xcode and copy `GenesisX.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved` back to `ios/Package.resolved`.

## Strings

The app reuses the web panel's strings. After changing `web/src/i18n/*.ts` or `ios/strings/*.json`, regenerate the tables from the repository root (Node 23.6 or later):

```bash
node ios/scripts/gen-strings.mjs
```

CI fails when the tables are out of date (`--check`).

## Limitations

- **Passkeys** work only on the server's own website, because a passkey belongs to the website's domain and the app would need that domain's associated-domains file. Sign in to the app with a password or an API key; you can still add passkeys in the panel.
- An API key signs in with its scopes. Use a full-access (`*`) key: a `read` or `run` key can look around but cannot start chats, decide approvals or change settings.
- The app is not on the App Store. Build and sign it yourself, or distribute it to your own testers with Xcode Cloud and TestFlight. The Mac app shares the iOS app's bundle identifier, so App Store Connect can offer both as one app; give Xcode Cloud a second workflow that archives the GenesisXMac scheme for macOS.

## Third-party code

- [SwiftTerm](https://github.com/migueldeicaza/SwiftTerm) (MIT): the terminal.
- [noVNC](https://github.com/novnc/noVNC) 1.7.0 (MPL-2.0): the remote desktop, its unmodified source bundled into one file, `App/Resources/VNC/novnc.js`, with its licence next to it.
- [Geist](https://github.com/vercel/geist-font) (SIL OFL 1.1): the fonts, in `App/Resources/Fonts/`.
