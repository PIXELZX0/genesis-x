# Genesis X for Firefox and Chrome

A browser extension with two parts:

- **Chat beside any page.** The web panel's chat in the browser's side panel. **Page** above the message box attaches the text of the page you are looking at, **Screenshot** a picture of what is visible. Right-click a page or a selection to send it.
- **Agents in your browser.** Agents you chat with can read pages, click and type in your own browser, where you are signed in, with the `user_browser` tool.

## Install

Each release has `genesis-x-chrome-<version>.zip` and `genesis-x-firefox-<version>.zip`.

- **Chrome, Edge and others based on Chromium (116 or later):** unpack the zip, open `chrome://extensions`, turn on **Developer mode**, press **Load unpacked** and pick the folder.
- **Firefox (128 or later):** release versions of Firefox install only add-ons signed by Mozilla. If the release has a `.xpi`, open that. Otherwise load the zip for the time being under `about:debugging` › This Firefox › **Load Temporary Add-on**; it is gone when Firefox closes.

Press the Genesis X button in the toolbar, enter the address of your server and press **Connect**. A tab opens on the server, where you confirm (and sign in, if you are not). The extension then has a sign-in of its own for 90 days; **Settings › Disconnect** ends it. The server has to be the same version as the extension or later.

## Agents in your browser

Three things have to be on:

1. **Settings › Let agents use this browser** in the extension. It is off at first.
2. The **Your browser** tool in the agent's settings in the panel.
3. The site. The first time an agent wants to use one, the extension asks: **Don't allow**, **This time** (until the browser closes) or **Always**. The browser asks once more, since the extension has no access to any site before that. **Settings** lists the answers and forgets them.

**Screenshots for agents** are a setting of their own, because browsers only allow them with access to all sites. Agents still ask for each site.

What agents cannot do:

- see the titles or addresses of tabs on sites you have not allowed;
- read or fill in passwords, one-time codes and card details;
- use the Genesis X panel, where they could approve their own requests;
- pick files, or see inside frames from other sites;
- use your browser from chats that other people or outside services write in. Only chats, tasks and schedules you started yourself reach it.

Clicks and keys are made by script, so the few sites that insist on real ones ignore them. The agent's tool policy applies too: its rules match the action, or the address for `open` and `navigate` (for example `user_browser` · `click` → ask). Each action is in the audit log with its site.

## Development

The source is in `web/extension`, next to the panel it shares the chat with (`web/src/server.ts` is where the two differ).

```bash
cd web && npm ci
npm run extension                    # dist/chrome and dist/firefox, to load as they are
node extension/build.mjs --zip       # and the zips
```

| Path | What |
| --- | --- |
| `src/background.ts` | The connection to the server (`/api/orgs/{org}/devices/connect`), signing in, the menu |
| `src/actions.ts`, `src/inPage.ts` | The tool's actions, and the function that runs inside pages |
| `src/sites.ts` | Which sites agents may use |
| `src/panel.tsx`, `src/ask.tsx` | The side panel, and the window that asks while the panel is closed |

Chrome runs it as Manifest V3. Firefox gets Manifest V2, which keeps the background page and so the connection open.

CI (`.github/workflows/extension.yml`) builds both zips and attaches them to releases. With the repository secrets `GX_AMO_ISSUER` and `GX_AMO_SECRET` (an API key from addons.mozilla.org › Tools › Manage API Keys), it also has Mozilla sign the Firefox one, unlisted, and attaches the `.xpi`.
