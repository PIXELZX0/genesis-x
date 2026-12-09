# Genesis X for iPhone and iPad

A native SwiftUI client for a Genesis X control plane. It covers everything the web panel does: chat with agents (live events, steering, approvals, pictures), agents and every one of their settings (harness, memory, skills, plugins, MCP, hooks, channels, evals, schedules, webhooks), computers with a terminal, a remote desktop, files, activity and snapshots, and the admin pages (members and teams, API keys, providers, plugins, email, nodes, audit log, updates). It speaks to the same HTTP and WebSocket API as the panel, so a server needs no changes beyond being 0.3.0 or later.

On iPad it uses a sidebar and split views; on iPhone, tabs. It follows the device language (English or Korean), and the account screen changes it.

## Layout

| Path | What |
| --- | --- |
| `project.yml` | XcodeGen spec: the app, its UI tests and the packages |
| `App/` | The app: `Root/` (connect, sign-in, navigation), `Core/` (theme, state, shared views), `Screens/` |
| `GXKit/` | Swift package with the client, models, formatting and translations. Foundation only, so it builds and tests on Linux too |
| `UITests/` | UI tests that run on a simulator |
| `strings/` | Strings only the app uses; the rest come from the web panel |
| `scripts/gen-strings.mjs` | Builds GXKit's translation tables from `web/src/i18n` and `strings/` |

## Build and run

You need a Mac with Xcode 26 and [XcodeGen](https://github.com/yonaskolb/XcodeGen):

```bash
brew install xcodegen
cd ios && xcodegen generate && open GenesisX.xcodeproj
```

Pick the GenesisX scheme and a simulator, then run. To install on your own iPhone or iPad, select the GenesisX target, open Signing & Capabilities, choose your team (a free Apple ID works for personal devices) and change the bundle identifier if Xcode asks. You can also set `DEVELOPMENT_TEAM` in `project.yml` so every regenerated project keeps it.

On first launch, enter your server's address (for example `https://gx.example.com` or `192.168.0.10:8080`) and sign in with your email and password, or with an API key from the panel's API keys page. The app keeps the session in the Keychain and remembers several servers.

Self-hosted servers often run on a LAN address or plain HTTP, so the app allows both. It warns you when a connection is not encrypted.

## Tests

```bash
# Models, client and translations: on macOS or Linux
cd ios/GXKit && swift test

# Also against a real server: a fresh database, a local node and the echo provider
# (see "Development" in the main README). The tests sign up their own users.
GX_LIVE_URL=http://127.0.0.1:18090 swift test

# The app and its UI tests on a simulator
cd ios && xcodebuild test -project GenesisX.xcodeproj -scheme GenesisX \
  -destination 'platform=iOS Simulator,name=iPhone 17' CODE_SIGNING_ALLOWED=NO
```

The UI test that signs in runs only when you pass a server and an account: prefix the variables with `TEST_RUNNER_`, for example `TEST_RUNNER_GX_UI_SERVER=http://… TEST_RUNNER_GX_UI_EMAIL=… TEST_RUNNER_GX_UI_PASSWORD=… xcodebuild test …`.

CI (`.github/workflows/ios.yml`) runs the GXKit tests on Linux against a gx-server and gx-node built from the same commit, then builds the app without signing and runs the tests on an iPhone and an iPad simulator.

## Strings

The app reuses the web panel's strings. After changing `web/src/i18n/*.ts` or `ios/strings/*.json`, regenerate the tables from the repository root (Node 23.6 or later):

```bash
node ios/scripts/gen-strings.mjs
```

CI fails when the tables are out of date (`--check`).

## Limitations

- **Passkeys** work only on the server's own website, because a passkey belongs to the website's domain and the app would need that domain's associated-domains file. Sign in to the app with a password or an API key; you can still add passkeys in the panel.
- An API key signs in with its scopes. Use a full-access (`*`) key: a `read` or `run` key can look around but cannot start chats, decide approvals or change settings.
- The app is not on the App Store. Build and sign it yourself as described above.

## Third-party code

- [SwiftTerm](https://github.com/migueldeicaza/SwiftTerm) (MIT): the terminal.
- [noVNC](https://github.com/novnc/noVNC) 1.7.0 (MPL-2.0): the remote desktop, its unmodified source bundled into one file, `App/Resources/VNC/novnc.js`, with its licence next to it.
- [Geist](https://github.com/vercel/geist-font) (SIL OFL 1.1): the fonts, in `App/Resources/Fonts/`.
