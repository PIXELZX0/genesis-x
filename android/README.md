# Genesis X for Android

A native Jetpack Compose client for a Genesis X control plane, the Android sibling of the app in `ios/`. It covers the day-to-day work:

- **Chat with agents**: live events, the steps of a run folded into one line, approvals in the chat, pictures, files and photos to send, files the agent sends, voice messages, replies read aloud (with a voice set up under **Providers › Text to speech**), artifacts, earlier conversations, `/new`, fork, steering and interrupting.
- **Chat with people**: team chats, plus direct and group chats.
- **Home**: what waits for you (approvals with everything the call would do, unread chats), what agents are working on, recent runs, and a box at the bottom that hands an agent its next task.
- **Everything else in the app**: agents and their recent runs, approvals and the vault.

Agent settings, computers and organization settings stay in the web panel; More › Open web panel opens it. It speaks to the same HTTP and WebSocket API as the panel and the iOS app.

Three extras:

- **Home-screen widgets** (Glance):
  - Approvals, Agents, Ask an agent, and Custom widget. A custom widget is one an agent made, drawn the way the panel and the iOS app draw it.
  - Placed widgets refresh every 15 minutes, the shortest period Android allows in the background, and whenever the app changes something.
  - A widget's screen has **Add to Home Screen**. Launchers without that ask you to pick a custom widget when you place it.
- **Agent access** (More › Agent access, servers from 0.8.0): agents you chat with can use this phone's calendar, contacts and location, and read Health Connect data.
  - It works while the app is open, and for a minute after you leave it.
  - Health Connect is read-only on Android: summaries and queries, no logging.
- **Vault autofill**:
  - Pick Genesis X in Settings › Passwords, passkeys & accounts.
  - Android's Autofill then offers the vault's logins in other apps.
  - On Android 14 and later, Credential Manager also offers the vault's passkeys. The server signs them, as for the iOS AutoFill extension.

Signing in works with a password, an API key or a passkey. A passkey sign-in, and opening the vault with one, goes through the server's sign-in page in a browser tab, which returns to the app through a `genesisx://auth` link.

It follows the device language (English or Korean), and the account screen changes it.

## Layout

| Path | What |
| --- | --- |
| `app/src/main/java/io/genesisx/app/core/` | The client (OkHttp), models, the conversation state, translations, formatting and saved servers. Sign-ins are encrypted with a key in the Android Keystore |
| `…/ui/` | Theme (the panel's colours, Geist), shared components, Markdown, characters and navigation |
| `…/screens/` | The screens, one file per area |
| `…/device/` | Agent access: the `/api/orgs/{org}/devices/connect` socket and the calendar, contacts, location and Health Connect services |
| `…/widgets/` | The Glance widgets, the custom-widget renderer (`WidgetCanvas`), refreshes and pinning |
| `…/autofill/` | The Autofill service, the passkey provider and the vault picker they share |
| `app/src/main/assets/strings-android/` | Strings only the Android app uses (`android.*`); the rest come from GXKit's tables, which are built from the web panel's |
| `tools/check-strings.py` | Lists string keys the code uses that no table has (CI runs it) |
| `tools/widget-icons.mjs` | Regenerates `assets/widget-icons.json`, the lucide icons custom widgets can use |

The build copies what it shares with the iOS app at build time:

- the Geist fonts, the character paint maps and the icon, from `ios/App/Resources`;
- the translation tables, from `ios/GXKit/Sources/GXKit/Resources/strings`.

## Build

You need JDK 21 and the Android SDK with platform 37.2. Then:

```bash
cd android
echo "sdk.dir=$ANDROID_HOME" > local.properties
./gradlew assembleDebug          # app/build/outputs/apk/debug/app-debug.apk
./gradlew testDebugUnitTest      # Markdown and conversation-state tests
python3 tools/check-strings.py   # missing string keys
```

The debug build installs next to a release one (`io.genesisx.app.debug`). On an ARM64 Linux host, the SDK's aapt2 is x86-64 only. Run it under qemu-user: point `android.aapt2FromMavenOverride` in `~/.gradle/gradle.properties` at a wrapper. The wrapper must be named `aapt2` and run `qemu-x86_64 -L /usr/x86_64-linux-gnu <real aapt2> "$@"`.

## Releases

`.github/workflows/android.yml` runs the string check and the unit tests, then builds a release APK:

- on each push to main that touches the app: signed, and kept as a workflow artifact;
- for each published GitHub release: attached to the release as `genesis-x-<version>.apk`.

The version is the workspace version in `Cargo.toml`.

Signing uses four repository secrets. To make a keystore once:

```bash
keytool -genkeypair -v -keystore release.jks -alias genesisx -keyalg RSA -keysize 4096 -validity 36500
base64 -w0 release.jks   # → GX_ANDROID_KEYSTORE_BASE64
```

| Secret | What it holds |
| --- | --- |
| `GX_ANDROID_KEYSTORE_BASE64` | The keystore, base64-encoded |
| `GX_ANDROID_KEYSTORE_PASSWORD` | The keystore password |
| `GX_ANDROID_KEY_ALIAS` | The key alias (`genesisx` above) |
| `GX_ANDROID_KEY_PASSWORD` | The key password; leave it out when it is the keystore password |

Keep the keystore safe. Android installs an update only when it is signed with the same key.

Without the secrets, the workflow builds an unsigned APK and attaches nothing.

To build a signed APK locally, set the same names as environment variables, with `GX_ANDROID_KEYSTORE` as the keystore's path, and run `./gradlew assembleRelease`.
