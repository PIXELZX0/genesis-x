# Genesis X for iPhone, iPad and Mac

A native SwiftUI client for a Genesis X control plane. It covers the day-to-day work: chat with agents (live events, steering, approvals, pictures, files from the Files app or the camera, files the agent sends, opened in Quick Look, earlier conversations), chat with people (team chats, direct and group chats, unread counts), agents and their settings (harness, memory, skills, MCP, hooks, channels, evals, schedules, webhooks), computers with a terminal, a remote desktop, files, activity and snapshots, automation, approvals, skills, widgets and the vault. Organization and server settings (members and teams, model providers, plugins, email, API keys, nodes, the audit log, updates, system email) are only in the web panel; More › Open web panel opens it. It speaks to the same HTTP and WebSocket API as the panel, so a server needs no changes beyond being 0.3.0 or later. Chats with people need 0.4.0 or later and attaching files needs 0.4.4 or later; on older servers those parts stay empty or report the server's error.

Message boxes have a microphone when the organization has a speech-to-text model (the web panel's **Providers › Speech to text**, servers from 0.7.5): with a live model (ElevenLabs, OpenAI or Gemini) the words appear while you speak, streamed through the server; with other providers the recording is transcribed when you stop.

With a voice set up (**Providers › Text to speech**), each reply has a **Listen** button, and the voice messages agents send play in the chat.

The **Apple Watch app** (watchOS 10, installed with the iPhone app) starts with the requests that wait for you, then lists the organization's agents and which of them are working. It opens your latest chat with each, and sends a message by voice (recorded, then transcribed by the organization's model, shown for you to send or say again), by dictation or Scribble. Replies show as they come in. A request opens on its own page: the question, everything the call would do, and Approve and Deny under it. It needs no sign-in: the iPhone app gives it the server, the organization and a sign-in of its own (`POST /api/auth/device-session`, so signing out on another device does not sign the watch out), and signing out on the iPhone signs the watch out too. If the watch's sign-in ends, it asks the iPhone for a new one when the phone is nearby. watchOS keeps WebSockets for audio-streaming apps, so the watch asks the server for new messages instead of following live events, and sends recordings instead of streaming them.

**Agent access** (Account › Agent access, servers from 0.8.0) lets agents you chat with use your iPhone's calendar, reminders, location, contacts, Apple Music and Health data. See [Agent access](#agent-access).

The home page is a brief: what waits for you (approvals with everything the call would do, unread chats), what agents are working on, recent runs, and a box at the bottom that hands an agent its next task. On iPad it uses a sidebar and split views; on iPhone, tabs (Overview, Chat, Agents, Approvals, More). It follows the device language (English or Korean), and the account screen changes it.

The Mac app is the same code built natively for macOS 14 or later (not Mac Catalyst): one window with the iPad's sidebar and split views (design: `design/screens-ios/19-mac-chat.png`, `20-mac-computer.png`), a menu bar with an Account menu (switch server, sign out), Settings (⌘,) for the account and language, Return to send and Option-Return for a new line, and files dropped on the message box to attach them. It has no camera, and swiping to delete becomes a Delete item in the row's context menu.

## Layout

| Path | What |
| --- | --- |
| `project.yml` | XcodeGen spec: the iOS app (`GenesisX`), its AutoFill extension (`GenesisXAutoFill`), widgets (`GenesisXWidgets`) and watch app (`GenesisXWatch`), the Mac app (`GenesisXMac`) and its widgets (`GenesisXMacWidgets`), the UI tests and the packages |
| `App/` | The app, for both platforms: `Root/` (connect, sign-in, navigation), `Core/` (theme, state, shared views; `Platform.swift` holds what differs between iOS and macOS), `Screens/` |
| `GXKit/` | Swift package with the client, models, formatting and translations. Foundation only, so it builds and tests on Linux too |
| `AutoFill/` | The AutoFill credential provider: vault passwords and passkeys in Safari and other apps (iOS 17) |
| `Watch/` | The Apple Watch app (`GenesisXWatch`, watchOS 10): agents, chats by voice, approvals |
| `Widgets/` | The widgets (WidgetKit), for iOS and macOS: Custom widget, Approvals, Agents, Ask an agent |
| `Shared/` | Code the app and its extensions share: the account AutoFill and the widgets use, the identities iOS suggests, Face ID, the characters, and in `Widgets/` the widget renderer, its icons and `genesisx://` links |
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

### Vault and AutoFill

**Vault** (in the sidebar, or under More on the iPhone) holds the organization's logins, passkeys and API keys that agents use without seeing them. It opens with your password or a passkey and locks again after 15 minutes unused (the server keeps the lock, per sign-in). Add or change items there; a password or the current one-time code shows after Face ID, and each time goes to the server's audit log.

To fill vault passwords and use vault passkeys on the iPhone, turn on **Genesis X** in Settings › General › AutoFill & Passwords. The extension uses the server and organization the app is signed in to (shared through the keychain group `io.genesisx.shared`) and asks for Face ID every time. Passkeys never reach the phone: the server signs each sign-in, so a passkey you create on the iPhone is also there for the agents you give its login to. The app and the extension need the **AutoFill Credential Provider** capability and the keychain group on your App ID; automatic signing adds them, and `GX_BUNDLE_ID` gives the extension `<your id>.autofill`.

### Widgets

The app adds four widgets to the Home Screen (iPhone and iPad), the Lock Screen and the Mac desktop:

- **Custom widget**: one of the widgets agents made for you (see [Widgets](../docs/agents.md#widgets)). Pick which in Edit Widget; until you do, it shows your newest. Small, medium, large and extra large, and on the Lock Screen circular, rectangular and inline, each drawn from the widget's layout by `Shared/Widgets/WidgetRenderer.swift`.
- **Approvals**: how many tool calls wait for you and the first of them (small, medium, Lock Screen circular and inline).
- **Agents**: your agents and which are working (medium, large).
- **Ask an agent**: one tap starts a chat with an agent you pick (small).

More › Widgets in the app (and Widgets in the iPad and Mac sidebar) lists your custom widgets with their sizes, data and refresh, and **Make a widget** starts a chat that asks an agent for one. Tapping a widget opens the app on its page, chat or approvals with a `genesisx://` link.

The widgets sign in with the server and organization the app is on, which the app keeps in the keychain group `io.genesisx.shared` (as for AutoFill; on the Mac too now). They ask the server again every 15 minutes, and a custom widget soon after its refresh command runs; WidgetKit may wait longer. Signing needs the keychain group on the widget extensions' App IDs as well, `<your id>.widgets`, which automatic signing adds.

### Passkeys

The app signs in and opens the vault with the account's passkeys (add them in the app under **Account**, or in the panel). A passkey belongs to the server's domain, and iOS lets an app use one only for domains the app was built with. Give them to the build:

```bash
GX_PASSKEY_DOMAINS="gx.example.com" GX_BUNDLE_ID=com.example.genesisx GX_TEAM_ID=ABCDE12345 ios/scripts/generate.sh
```

and tell the server about the app, so it serves the association file Apple checks (Apple fetches it through its CDN, so the server must be reachable from the internet at that HTTPS domain):

```bash
GX_IOS_APP_IDS=ABCDE12345.com.example.genesisx
```

With both, **Sign in with a passkey** and **Unlock with a passkey** use the system's sheet, and **Account › Passkeys** adds one on this device (synced through iCloud Keychain). For any other server, the same buttons open the server's sign-in page in a browser sheet, where Safari offers the passkey (or the password); the page sends back a one-time code only this app can use, and Safari stays signed out. The associated-domains entitlement needs an App ID with that capability; automatic signing adds it.

## Agent access

Agents can use what a person shares from their iPhone or iPad (`App/Device/`, iOS only):

| Tool | What the agent can do | Framework |
| --- | --- | --- |
| `calendar` | list calendars; list, add, change and delete events (one occurrence or this and later ones) | EventKit |
| `reminders` | list lists; list, add, change, tick off and delete reminders | EventKit |
| `location` | where the phone is now, with its address; addresses to coordinates and back | Core Location |
| `contacts` | search, read, add, change and delete contacts | Contacts |
| `apple_music` | search the catalog, the library and recently played; play, pause, skip in the Music app; add to the library; make and add to playlists | MusicKit |
| `health` | one day's summary; any of about thirty types per hour, day, week or month, or as samples; sleep by night and stage; workouts; log weight, water, food, caffeine, blood glucose or mindful minutes | HealthKit |

How it works:

- Each service is off until the person turns it on under **Account › Agent access**, which asks iOS for its permission then. The choices are kept per server.
- While one is on and the app is open (and for the short while iOS lets it run after you leave it), the app holds a WebSocket to `/api/orgs/{org}/devices/connect` for the organization it is in, says which services are on, and answers the agents' calls (`GET /api/orgs/{org}/devices` lists them). When the phone is not connected, the agent is told to ask the person to open the app. Screen Time is not offered: iOS lets no app read its usage figures.
- An agent needs its **iPhone** tool group (`device`) turned on. Its calls reach the phone of the person who started the session, and only in sessions that person started: chats, tasks, API calls and their own schedules, and subagents of those. Chat rooms, Slack and other channels, webhooks and messages between agents never reach anyone's phone, since other people write to those.
- Each call is in the audit log (`device.use`), and the tool policy applies: for example `calendar` · `delete_*` → **ask** has a person approve deletions, and `contacts` · `*` → **deny** keeps contacts out of one agent's reach. Recent calls also show on the Agent access screen.

Building it needs two things on the app's identifier, besides the usage descriptions `project.yml` already has:

- **HealthKit**: `project.yml` gives the app the entitlement; automatic signing turns the capability on, and on Xcode Cloud `scripts/register-ids.py` does.
- **MusicKit** for the Apple Music catalog: turn it on at developer.apple.com › Certificates, Identifiers & Profiles › Identifiers › the app's identifier › **App Services** › MusicKit. The App Store Connect API cannot do this, so do it once by hand. Without it, Music library and player calls still work, but catalog search and playing from the catalog fail. Playing from the catalog also needs an Apple Music subscription.

## Tests

```bash
# Models, client and translations: on macOS or Linux
cd ios/GXKit && swift test

# Also against a real server: a fresh database, a local node and the echo provider
# (see docs/development.md). The tests sign up their own users.
GX_LIVE_URL=http://127.0.0.1:18090 swift test

# The Mac app (it shares the iOS app's sources)
cd ios && xcodebuild build -project GenesisX.xcodeproj -scheme GenesisXMac \
  -destination 'generic/platform=macOS' CODE_SIGNING_ALLOWED=NO

# The app and its UI tests on a simulator
cd ios && xcodebuild test -project GenesisX.xcodeproj -scheme GenesisX \
  -destination 'platform=iOS Simulator,name=iPhone 17' CODE_SIGNING_ALLOWED=NO
```

The UI test that signs in runs only when you pass a server and an account: prefix the variables with `TEST_RUNNER_`, for example `TEST_RUNNER_GX_UI_SERVER=http://… TEST_RUNNER_GX_UI_EMAIL=… TEST_RUNNER_GX_UI_PASSWORD=… xcodebuild test …`.

CI (`.github/workflows/ios.yml`) runs the GXKit tests on Linux against a gx-server and gx-node built from the same commit. Xcode Cloud builds the apps and runs their tests (below). Started by hand, the workflow also builds the iOS and Mac apps without signing and runs the tests on an iPhone and an iPad simulator.

## Xcode Cloud

Xcode Cloud can build every push, run the tests on iPhone and iPad simulators and send tagged builds to TestFlight. It needs a paid Apple Developer Program membership. The Xcode project is generated, not committed: `ci_scripts/ci_post_clone.sh` installs XcodeGen, generates the project with your settings and resolves its packages before Xcode Cloud builds it. `ci_scripts/ci_post_xcodebuild.sh` writes the latest commit subjects as TestFlight's "What to Test" notes.

Set it up once:

1. In [App Store Connect](https://appstoreconnect.apple.com) › Apps, add an iOS app with your bundle identifier (register it under Certificates, Identifiers & Profiles first if it is not listed).
2. On your Mac, generate the project with the same team and bundle identifier, as above, and open it in Xcode 26.
3. Choose Product › Xcode Cloud › Create Workflow, select the GenesisX product and let Xcode Cloud access the GitHub repository (it installs an app on the repository).
4. Edit the workflow:
   - **Environment:** Xcode 26 and the latest macOS. Under Environment Variables add `GX_BUNDLE_ID` (and `GX_TEAM_ID` if you are not on the team in `project.yml`) with the values from step 2, and an App Store Connect API key as three secrets: `ASC_KEY_ID`, `ASC_ISSUER_ID` and `ASC_PRIVATE_KEY` (the `.p8` file's contents). Make the key under Users and Access › Integrations › App Store Connect API, with the Admin or App Manager role.
   - **Start conditions:** Branch Changes on `main` for checks, and Tag Changes on `v*` for releases. You can use two workflows: one that builds and tests every change, one that archives tags.
   - **Actions:** Test (scheme GenesisX, an iPhone and an iPad simulator), Build (macOS, scheme GenesisXMac) and Archive (iOS, deployment preparation TestFlight and App Store).
   - **Post-actions:** TestFlight Internal Testing, with your testers' group.
5. Save, then start a build (Product › Xcode Cloud › Start Build) or push.

Xcode Cloud signs on its own, but it does not register a bundle identifier that is new (such as the AutoFill extension's, `<bundle id>.autofill`, the widgets', `<bundle id>.widgets`, or the watch app's, `<bundle id>.watchkitapp`) or turn on a capability that is new on one, and the archive then fails at "Exporting for App Store Distribution". `ci_scripts/ci_post_clone.sh` therefore runs `scripts/register-ids.py`, which uses the API key to register the app's, the extensions' and the watch app's identifiers and turn on what they sign with (AutoFill Credential Provider, and Associated Domains when `GX_PASSKEY_DOMAINS` is set). It changes nothing that is already there. Without the key it only says it skipped; register the identifiers under Certificates, Identifiers & Profiles yourself, or run the script once on your Mac with the same variables.

Builds from a tag `vX.Y.Z` get that version (any `-beta.N` part is dropped, as the App Store needs plain numbers), and every build gets Xcode Cloud's build number, so uploads never collide. Xcode Cloud signs archives itself with your team's cloud-managed certificates. You do not need to export any certificate.

When you create the workflow, Xcode may warn that the project is not in the repository. That is expected here: the project is generated on Xcode Cloud after cloning.

Xcode Cloud resolves Swift packages only from a committed `Package.resolved`, so the package versions are pinned in `ios/Package.resolved` and `generate.sh` copies it into the project. After changing a package in `project.yml`, run File › Packages › Update to Latest Package Versions in Xcode and copy `GenesisX.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved` back to `ios/Package.resolved`.

### TestFlight feedback as issues

The `testflight-feedback` workflow (`.github/workflows/testflight-feedback.yml`) opens a GitHub issue for each screenshot or crash that a tester sends from TestFlight, labelled `testflight` (and `crash`). It runs every 30 minutes and can be started by hand, with **dry run** to print the issues instead. It needs the same `ASC_KEY_ID`, `ASC_ISSUER_ID` and `ASC_PRIVATE_KEY` as repository secrets, and a repository variable `GX_BUNDLE_ID` if the app's identifier is not `io.genesisx.app` and the key sees more than one app. The issue has the comment, the build, the device and the screenshots; screenshots and crash logs are kept on the `testflight-feedback` branch, as App Store Connect's links expire. A tester's name and email are never fetched, because issues here are public, but whatever their screenshot shows is. Each submission gets one issue, even after that issue is closed. A run opens at most 30 issues, and the rest wait for the next run.

## Strings

The app reuses the web panel's strings. After changing `web/src/i18n/*.ts` or `ios/strings/*.json`, regenerate the tables from the repository root (Node 23.6 or later):

```bash
node ios/scripts/gen-strings.mjs
```

CI fails when the tables are out of date (`--check`).

## Limitations

- **Passkeys** need the server at an HTTPS domain name. The system's passkey sheet works only for the domains in `GX_PASSKEY_DOMAINS`; other servers go through the browser sheet. AutoFill can only open a locked vault with the password, because an extension cannot show the passkey sheet for the server.
- An API key signs in with its scopes. Use a full-access (`*`) key: a `read` or `run` key can look around but cannot start chats, decide approvals or change settings.
- The app is not on the App Store. Build and sign it yourself, or distribute it to your own testers with Xcode Cloud and TestFlight. The Mac app shares the iOS app's bundle identifier, so App Store Connect can offer both as one app; give Xcode Cloud a second workflow that archives the GenesisXMac scheme for macOS.

## Third-party code

- [SwiftTerm](https://github.com/migueldeicaza/SwiftTerm) (MIT): the terminal.
- [noVNC](https://github.com/novnc/noVNC) 1.7.0 (MPL-2.0): the remote desktop, its unmodified source bundled into one file, `App/Resources/VNC/novnc.js`, with its licence next to it.
- [Geist](https://github.com/vercel/geist-font) (SIL OFL 1.1): the fonts, in `App/Resources/Fonts/`.
