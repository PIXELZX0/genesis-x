# Configuration (gx-server)

| Environment variable | Default | Description |
|---|---|---|
| `GX_DATABASE_URL` | `postgres:///genesis_x?host=/var/run/postgresql` | PostgreSQL |
| `GX_BIND` | `0.0.0.0:8080` | Listen address |
| `GX_PUBLIC_URL` | `http://localhost:8080` | Externally visible URL. Used for node commands, webhook URLs and Origin checks. With `https://`, cookies get `Secure` |
| `GX_MASTER_KEY` | none | 32-byte base64 key that encrypts stored secrets (API keys, MCP env). Without it, or empty, `GX_DATA_DIR/master.key` is used, and created when missing. The server does not start when the key opens none of the secrets already stored |
| `GX_ALLOW_UNREADABLE_SECRETS` | `false` | `true` starts the server even so, when the old key is lost; the stored secrets then have to be entered again |
| `GX_DATA_DIR` | `./data` | Where the key file lives |
| `GX_ALLOW_SIGNUP` | `true` | With `false`, sign-up is closed after the first account. Only the starting choice: once a system administrator picks one under **Admin › Settings › Sign-up**, that applies |
| `GX_DEFAULT_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:server-<GX_VERSION>` (`:server` without `GX_VERSION`) | Default computer image (headless) |
| `GX_DESKTOP_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:desktop-<GX_VERSION>` (`:desktop` without `GX_VERSION`) | Desktop computer image |
| `GX_KALI_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:kali-<GX_VERSION>` (`:kali` without `GX_VERSION`) | Kali Linux computer image (OS choice "Kali Linux") |
| `GX_KALI_DESKTOP_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:kali-desktop-<GX_VERSION>` (`:kali-desktop` without `GX_VERSION`) | Kali Linux desktop computer image |
| `GX_NODE_IMAGE` | `ghcr.io/pixelzx0/genesis-x:latest` | Image used in the Add node screen's `docker run` command |
| `GX_SHUTDOWN_SECS` | `60` | When told to stop (SIGTERM), how long agent runs may take to finish their current step. Runs go on after the restart either way; keep the supervisor's kill timeout above this (Compose: `stop_grace_period`). |
| `GX_WORKERS` | `32` | Number of agents that run at the same time. A run that waits at a provider's limit (Providers › Limits) does not count |
| `GX_PLUGIN_REPO` | `PIXELZX0/genesis-x-plugins` | The official plugin repository, added to every organization (empty for none) |
| `GX_IOS_APP_IDS` | none | iOS apps allowed to use this server's passkeys with the system's sheet: `TEAMID.bundle.id`, comma-separated. Served in `/.well-known/apple-app-site-association` |

With the install script these go in `.env` in the install folder; see [Changing settings after install](install.md#changing-settings-after-install).
