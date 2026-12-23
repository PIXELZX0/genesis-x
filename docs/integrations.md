# Passkeys, vault, buckets and email

## Passkeys

After signing in with a password, add a passkey under the account menu › **Passkeys**. From then on, **Sign in with a passkey** on the login page (or the email field's autofill) signs in with a fingerprint, face or device PIN. Browsers allow passkeys only on HTTPS or `localhost`, and only at a domain name, not an IP address, so open the panel at its HTTPS domain to use them. A passkey works only at the host name it was added on.

## Vault

**Vault** (sidebar) keeps logins (username, password, one-time code, passkeys) and API keys, sealed with `GX_MASTER_KEY`. Agents use them without ever seeing them:

- **The vault is locked** for people. Before it shows anything, it asks for the account password or one of the account's passkeys, and it then stays open for that sign-in (that browser, app or API key) until it goes 15 minutes unused or **Lock** is pressed. A locked vault answers `423 Locked` with `"vault_locked": true`; unlock with `POST /api/vault/unlock` (`{"password"}`) or the passkey endpoints under `/api/vault/unlock/passkey/`. Unlocks and failed attempts go to the audit log. Agents are not affected: they use what they were given whether or not anyone has the vault open.

- Give an item to an agent (the item's **Agents**, or the agent's **Vault** tab) and turn on its **Vault** tool group. The agent gets a `credentials` tool: `list` shows names and sites, never secrets; `fill` types the username, password or current one-time code into a field; `passkey` answers a site's passkey request (sign in, or create one when the site offers it) after checking the page may use that relying party.
- **In the browser** (the **Browser** tool group), `fill` takes the field's CSS selector, and `frame` when the field is in an iframe, such as a sign-in form a page embeds from another site. It types only when the page, and every frame down to the field, is on one of the item's sites (or their subdomains): a page around a frame could take the keyboard while the secret is typed, so a login embedded from `auth.example.com` in `shop.example` needs both sites. `passkey` also answers requests from frames: a frame on another site than the page must be allowed by its iframe (`allow="publickey-credentials-get"`, or `-create` to make one), and the vault signs as that frame's origin with `crossOrigin` and `topOrigin`, as a browser does. The browser tool takes `frame` too (click, type, press, get_text, eval), and `navigate` lists the page's frames.
- **In desktop apps** (the **Desktop** tool group), `fill` takes the field's `x` and `y` on the desktop instead: it clicks there and types into the window that then has the focus, from stdin so the secret shows on no command line. A web browser window is refused (pages go through the browser's `fill`, which checks the site), and so is a fill during which another window took the focus. Any app may get the logins the agent was given, and an app that shows what is typed shows it in screenshots, which are not masked.
- The vault is the passkey authenticator. P-256 keys stay on the control plane, which signs for the agent's browser and for the iOS app, so a passkey made on an iPhone also works for the agents given its login, and the other way round.
- An API key reaches commands only as an environment variable: `bash` takes `secrets: ["OpenAI prod"]` and the command gets `$OPENAI_PROD` (each item's **Environment variable**). A login goes to commands the same way, as `$GITHUB_USERNAME`, `$GITHUB_PASSWORD` and `$GITHUB_TOTP` (the code current when the command starts) for a login named GitHub, as far as it has them: for `git`, `docker login --password-stdin` or a command-line sign-in.
- Every tool result is searched for the secrets of the agent's items before the model, the chat or the logs see it, and they show as `«secret:name»`. This catches secrets printed as they are, not ones a command transforms (reversed, base64). Treat an agent with `shell` and an API key or login like a person you lent it to.
- An agent that needs a login or key it was not given asks for it with `request_secret`, and the person enters it in the chat, straight into the vault (see [Asking a person](agents.md#asking-a-person-secrets-and-the-screen)).
- With `vault_save`, an agent that signs up somewhere saves the login it made (`credentials` with `generate` makes a password and saves it first) and passkeys sites create.
- **Who sees it**: **Only me** (not even admins), **Team** or **Organization**. Everyone with access sees the names; only people who manage an item (its owner, and for shared items admins and team maintainers) see its secrets, change it or give it to agents. Showing a secret, a code, every agent use and every change go to the audit log.

The iOS app has the vault too (**Vault** in the workspace list), behind the same lock: add logins and API keys, show a password or the current code after Face ID, and remove passkeys. Its **AutoFill** extension (iOS 17, Settings › General › AutoFill & Passwords › Genesis X) fills vault passwords and signs in and up with vault passkeys in Safari and other apps, on the server and organization the app is signed in to; when the vault is locked it asks for the account password. Passkeys need the site's domain over HTTPS, as on any device.

The app signs in and opens the vault with the account's passkeys as well. An app built for the server's domain (see [ios/README.md](../ios/README.md#passkeys)) uses the system's passkey sheet; to allow it, set `GX_IOS_APP_IDS` so the server lists the app in `/.well-known/apple-app-site-association`. Any other build opens the server's `/app-auth` page in a browser sheet, where the person signs in with a passkey or password. The page hands back a code that works once, for 2 minutes, and only for the app that started it (PKCE), and the browser itself stays signed out.

Agent passkeys need nodes and computer images from 0.7.0 or later (the node reports `browser_vault`). Frames and desktop apps need nodes and computer images from this release (the node reports `frames_desktop_fill`); only Firefox, the images' browser, works in frames, so a computer whose browser is Chromium answers passkey requests from the page only.

## Buckets (S3)

**Storage** (sidebar) connects S3-compatible buckets: AWS S3, Cloudflare R2, MinIO, Backblaze B2, Wasabi and the like. A bucket is storage agents share: a file one agent saves there, every agent with the bucket can find and use. Give the endpoint, region, bucket, an optional folder to keep Genesis X inside, path-style addressing (MinIO, R2 and most self-hosted services) and an access key. The secret key is sealed with `GX_MASTER_KEY` and never reaches a computer. **Test** lists the bucket and writes and deletes a small object; the folder icon browses it. A bucket belongs to the organization (admins) or to a team (the team's agents only).

- **Which agents**: **Agents** in a bucket's settings gives it to every agent of the organization (or of the bucket's team), read only or read and write. Agents made later get it too, and their **Storage** tool group is turned on. Otherwise give it to agents one by one on an agent's Settings tab. When both apply, the wider access wins.
- **The `s3` tool** lists folders, shows an object's details, downloads an object onto a computer (`~/downloads/` by default), uploads a file from one (up to 5 GB), deletes, and makes a time-limited share link (an hour by default, at most 7 days). Transfers go straight between the computer and the bucket over a pre-signed URL; when the computer cannot reach the bucket, the server relays the bytes. Uploads, deletes and share links are recorded in the audit log.
- **Finding each other's files**: an upload takes a `note`, one line saying what the file is. Genesis X records which agent saved each file and its note; `list` and `info` show them, and `recent` lists the files agents saved most recently across the agent's buckets. The system prompt tells agents to look there before making a file again and to leave a note when they save. The Storage page shows the files agents saved lately, and browsing a bucket shows who saved each file.
- **Chat files** are kept in PostgreSQL. Earlier releases let an organization keep them in a bucket instead; the server now moves those back into the database in the background, a file at a time, and the bucket's row shows how many are left. Such a bucket can be disconnected once they are all moved.

## Copying between computers

A file or folder can be copied from one computer to another, also across nodes. The bytes go through the control plane, so the two computers need not reach each other. A folder is packed with tar and gzip on the source and unpacked on the destination; a copy moves at most 20 GB (packed), and the source needs that much free space in `/tmp` while it is sent.

- **People**: in a computer's **Files** tab, the send icon on a row (or **Send to computer** above an open file) picks another running computer you can use and the path there. The window follows the copy; closing it does not stop it. It needs the right to use both computers, as their terminals do.
- **Agents**: `transfer_file` (the **Files** tool group, when the agent has more than one computer or may create one) copies `path` from `computer` (default: the default computer) to `to_path` on `to_computer`. Tool policy rules match both the source path and `to_computer:to_path`.
- **Where it lands** works like `cp`: when the destination is a folder (or ends in `/`), the copy goes inside it under its own name; otherwise it takes that path. A file already there is replaced; a folder is merged into an existing one. Without a destination path it lands in the home folder.

Every copy is recorded in the audit log (`vm.transfer`).

## Email (SMTP)

Genesis X sends email through SMTP servers you set up in the panel. Passwords are encrypted at rest with `GX_MASTER_KEY`. Each server has a host, a port, a security mode and a sender:

| Security | Usual port | |
|---|---|---|
| STARTTLS | 587 | Connects in plain text and upgrades with STARTTLS. The upgrade is required. |
| TLS | 465 | TLS from the first byte (SMTPS). |
| None | 25 | No encryption. Use it only for a relay on your own network. |

TLS checks the server's certificate against the public web roots (webpki), so a relay with a self-signed certificate works only with None.

There are two kinds of mail server:

- **System email** (**Admin › System email**, system administrators only) is the server's own mail. With it set up, the sign-in page offers **Forgot password?**, which mails a reset link that works once, for one hour. Setting a new password signs that account out everywhere else. **Members › Add member** with an address that has no account mails an invitation. The link works for 7 days and lets the person create an account and join the organization, even when sign-up is closed. A link is good for its own organization only: someone invited by several uses each link, signing in with the account they made with the first. Without system email the invitation is made all the same and its link is shown once, to copy and send yourself. Pending invitations are listed on the Members page, where they can be withdrawn. Links point to `GX_PUBLIC_URL`, so set it to the address people open the panel at. Emails are written in Korean when the person's browser asks for Korean, otherwise in English.
- **Email** (organization admins) lists the organization's mail servers. An agent sends email when its settings turn on the **Email** tool and pick one of these servers. It then gets a `send_email` tool (to, cc, bcc, reply_to, subject, a plain-text body and optional HTML, at most 50 recipients). **Allowed recipients** limits where a server sends: addresses (`boss@partner.io`) and domains (`example.com`, including its subdomains). Leave it empty to allow any address. Every email an agent sends is recorded in the audit log.
- **Agents can read this mailbox** (in a mail server's settings) lets those agents read its mail over IMAP too, logging in with the server's username and password. Give the IMAP host (the SMTP host when left empty), port and security (TLS on 993 by default; STARTTLS or none on 143). Agents then also get `read_email`: `list` the newest messages in a folder (only unread ones, or ones matching a sender, subject, text or date), `read` one by its uid (which marks it read unless told not to, and can copy its attachments to `~/mail/<uid>/` on the agent's computer), `mark` one read or unread, and list the `folders`. Bodies come back as text, HTML converted. Each message read is recorded in the audit log. Mailboxes made on a mail host can be read from the start (IMAP over TLS on port 993 of the host). The inbox icon next to **Send test** logs in and lists the folders, to check the settings.

**Send test** (organization servers) and **Send test email** (system email) send a message to your own address and show the server's error when it fails.

## Mail hosts (Mailcow, Mailu)

Genesis X can create mailboxes itself on mail servers it knows the admin API of: [Mailcow](https://mailcow.email) and [Mailu](https://mailu.io). An organization connects any number of them. On the **Email** page, an organization admin picks **Connect mail host** and gives:

- **Name**, and **Server**: Mailcow or Mailu.
- **URL**: where the server answers, such as `https://mail.example.com`. A path (`/admin`, `/SOGo`) is dropped.
- **API key**:
  - Mailcow: a read-write key from **System › Configuration › Access › API**. Allow the control plane's IP address for the key there.
  - Mailu: `API_TOKEN` from `mailu.env`, with the API turned on (`API=true`).
- **SMTP host** and **port**: where agents send mail. 587 uses STARTTLS and 465 TLS. The host defaults to the one in the URL.

The key is tried before anything is saved, and encrypted at rest with `GX_MASTER_KEY`.

**New mailbox** (on a host's row, or **Create a mailbox** next to an agent's mail server setting, which asks which host when there are several) takes the part before the @, one of the host's domains, a display name, a quota in MB (default 1024; 0 is no limit on Mailcow if the key may set it, and the domain's default on Mailu) and the recipients agents may send to. Genesis X creates the mailbox with a random 33-character password and adds it as a mail server that logs in as that mailbox. Nobody sees the password; reset it on the mail server if a person needs to sign in. From an agent's settings, the new server is picked for the agent; save the settings to keep it.

Deleting a mail server made this way asks whether to delete the mailbox on its host as well, with its mail. Disconnecting a host leaves its mailboxes in place, and their mail servers keep sending. Connecting, creating and deleting are recorded in the audit log.
