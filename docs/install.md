# Installing and running

- [Install with the script](#install-with-the-script)
- [Changing settings after install](#changing-settings-after-install)
- [Updates](#updates)
- [Nodes](#nodes)
- [Running from this repository](#running-from-this-repository)
- [Upgrading PostgreSQL](#upgrading-postgresql)
- [Troubleshooting](#troubleshooting)

## Install with the script

On a Linux host (Docker is installed if it is missing):

```bash
curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh | sh
```

The script installs the newest release into `~/genesis-x` and starts PostgreSQL and the control plane on port 8080 (`GX_PORT` picks another). It writes `docker-compose.yml` and a `.env` holding the generated database password and `GX_MASTER_KEY`, the key that encrypts stored provider keys; keep that file. Then open the panel, sign up (the first account becomes the administrator), and follow the node step the script prints.

Anyone who can open the panel can create an account until you close sign-up: **Admin › Settings › Sign-up › Invited people only** leaves it to people with an invitation link from **Members › Add member** (mailed when system email is set up, otherwise shown to copy). The setting takes effect at once, with no restart.

Run from a terminal, a first install asks where the panel listens (address and port; a port already in use is refused, with the next free one suggested), the URL people open it at, and whether to run a node on this host too. Settings given as variables are not asked, and reruns keep the answers in `.env`. Optional settings go in front of `sh` (after `sudo` when you use it):

| Variable | Default | |
|---|---|---|
| `GX_DIR` | `~/genesis-x` | Where to install |
| `GX_VERSION` | newest release | A release such as `0.1.0-beta.1` |
| `GX_ADDRESS` | every address | The host address the panel listens on, such as `127.0.0.1` behind a reverse proxy |
| `GX_PORT` | `8080` | The host port the panel listens on |
| `GX_PUBLIC_URL` | `http://localhost:<GX_PORT>` | The URL people open the panel at |
| `GX_LOCAL_NODE` | asked | `1` also runs a node on this host, joined without a token from the panel; `0` does not (and stops one set up before) |
| `GX_NODE_TOKEN` | | A join token from **Admin › Nodes › Add node**; also starts a node on this host |
| `GX_AUTO_UPDATE` | `1` | `0` turns off automatic updates |
| `GX_CHANNEL` | `stable` | Update channel: `stable` for stable releases only, `beta` for betas too |
| `GX_INSTALL_DOCKER` | `1` | Installs Docker with Docker's script (get.docker.com), or only the Compose plugin, when missing; `0` stops instead |

For example: `curl -fsSL …/install.sh | GX_PUBLIC_URL=https://genesis.example.com sh`. Without Docker, the script installs it through sudo (or directly as root) and starts it; when it was run by a user outside the `docker` group, it adds that user to the group, which takes effect at the next login. Run the script again to upgrade; it keeps `.env`.

### What is in the install folder

| Path | |
|---|---|
| `.env` | Settings and secrets: `POSTGRES_PASSWORD`, `GX_MASTER_KEY`, `GX_PORT`, `GX_PUBLISH`, `GX_PUBLIC_URL`, `GX_VERSION`, `GX_CHANNEL`, … Back it up |
| `docker-compose.yml` | The release's compose file. Services: `postgres`, `server` and `node` (started only when this host runs a node) |
| `install.sh` | A copy of the installer, used by `install.sh update` |
| `update/` | The update log and requests from **Admin › Updates** |

Volumes: `<project>_pg19` (the database), `<project>_data` (the server's data folder) and `<project>_node` (a node on this host). The project is the folder's name, `genesis-x` by default.

**Keep the two secrets.** `POSTGRES_PASSWORD` is set on the database when its volume is first created; changing it in `.env` afterwards locks the server out of the database. `GX_MASTER_KEY` encrypts the stored provider keys, MCP settings, hook, channel, mail and bucket secrets; without the same key they cannot be read. The server refuses to start when its key opens none of the stored secrets (see [Troubleshooting](#troubleshooting)).

## Changing settings after install

Change a value in `.env`, then recreate the containers so they read it. `docker compose restart` keeps the old environment.

```bash
cd ~/genesis-x
nano .env                               # or sed -i 's|^GX_PUBLIC_URL=.*|GX_PUBLIC_URL=https://gx.example.com|' .env
docker compose up -d postgres server    # add node when this host runs one (GX_NODE_TOKEN is set)
docker compose logs -f server           # "listening on … (public URL …)" shows the values in use
```

Plain `docker compose up -d` also starts the `node` service; on a host without a node token it fails to join (`node local-docker presented an unknown token`). Remove it with `docker compose rm -sf node`.

Running the install command again with variables does the same and keeps everything else, for example `curl -fsSL …/install.sh | GX_PUBLIC_URL=https://gx.example.com GX_PORT=4567 sh`. A rerun does not ask again; pass the values you want to change.

| To change | Set | Notes |
|---|---|---|
| The address people open | `GX_PUBLIC_URL` | Must be the exact URL in the browser's address bar: it is used for Origin checks, node commands, webhook URLs and links in emails. With `https://` cookies are `Secure`, so the panel no longer signs in over plain http. Passkeys belong to a host name: ones added at the old address do not work at the new one |
| The host port | `GX_PORT` and `GX_PUBLISH` | `GX_PUBLISH` is what compose publishes: `4567`, or `127.0.0.1:4567` with `GX_ADDRESS`. Nodes joined with the old port need their `GX_SERVER` changed too |
| The listen address | `GX_ADDRESS` and `GX_PUBLISH` | `127.0.0.1` behind a reverse proxy on the same host |

**Behind a reverse proxy.** Genesis X serves plain HTTP. For an HTTPS domain, point a proxy (Caddy, nginx, …) at the panel's port and set `GX_PUBLIC_URL` to the domain. The proxy must pass WebSockets (live events, terminals, VNC and nodes use them). With Caddy:

```
gx.example.com {
	reverse_proxy 127.0.0.1:4567
}
```

## Updates

**Automatic updates.** The script keeps a copy of itself in the install folder and adds a cron job that runs `install.sh update` once a day, at a random time. When a newer release is out on the install's channel, it runs that release's installer, which pulls the new images and restarts; database migrations run when the server starts. Agent runs in progress go on afterwards (see [Restarts and updates](agents.md#restarts-and-updates)); if you run the server without the Compose file, give it at least 90 seconds to stop before killing it. Output goes to `update/update.log` in the install folder. Run `~/genesis-x/install.sh update` to update right away. To stay on one release, install with `GX_AUTO_UPDATE=0` (this removes the cron job).

**Update channels.** `stable`, the default, follows stable releases only; `beta` also takes betas. To switch, run the install command again with the channel, for example `curl -fsSL …/install.sh | GX_CHANNEL=beta sh` (add `-s node` on a node). The channel is kept in `.env`. Updates never move an install to an older release. If you switch from `beta` to `stable` while running a beta newer than the newest stable release, the install stays on that beta until stable catches up. Only `GX_VERSION` installs an older release, because a database already migrated by a newer release may not work with an older one. Nodes installed by the script update themselves the same way. Hosts update at different times of day, so the control plane and its nodes can run different releases for up to a day. Installs from 0.1.0-beta.1 get automatic updates once you run the install command again.

**Updating from the panel.** **Admin › Updates** shows the release of the control plane and of each node, the newest release on the channel (checked on GitHub, at most hourly unless you press **Check now**), the automatic update schedule and the update log. **Update to …** asks the host to update: the install folder's `update/` directory is mounted into the containers, the panel writes a request there, and a cron job that runs `install.sh watch` every minute starts the update. Nodes are asked over their connection and update their own host the same way. This works for install-script installs on 0.1.2 or later (older ones get it when they update), including those with `GX_AUTO_UPDATE=0`; other installs show their version only.

## Nodes

### Adding a node on another host

**Admin › Nodes › Add node** makes a join token and shows the command for it. On a host with Docker, run:

```bash
curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh |
  GX_SERVER=https://genesis.example.com GX_NODE_TOKEN=gxn_… sh -s node
```

This installs gx-node with Docker Compose into `~/genesis-x-node` and waits until it registers with the control plane. `GX_SERVER` must be an address this host can reach, not `localhost`. The node takes the host's name unless you set `GX_NODE_NAME`; `GX_NODE_LABELS` (for example `region=seoul,gpu=a10`) and `GX_NODE_MAX_VMS` are optional. Run the same command again to upgrade. A control plane installed by the script tells the panel its release, so the command it shows installs nodes of the same release.

The pencil on a node's row renames it. The node keeps running: the control plane knows it by its token, and a restarted node keeps the new name.

To add a node without the install script, run the container yourself:
```bash
docker network create gx-net 2>/dev/null; docker run -d --name gx-node --restart unless-stopped --network gx-net \
  -v /var/run/docker.sock:/var/run/docker.sock -v gx-node:/var/lib/genesis-x/node \
  -e GX_SERVER=https://genesis.example.com -e GX_NODE_TOKEN=gxn_… -e GX_NODE_NAME=seoul-a1 \
  ghcr.io/pixelzx0/genesis-x:latest gx-node
```

### Using a whole node as a computer

To give agents a real server instead of a container, the system administrator picks **Whole node** under **Computers › New computer** and chooses a node. The node must be online, run no computers, and run a release that supports it (the panel marks older nodes; update them first). Its CPUs and memory become the computer's.

On a Docker or Podman node, gx-node starts a privileged container from the computer image (`--privileged --pid=host`). gx-vm in it binds its port in the container's network, where the node reaches it as usual, then joins the host's mount, network, UTS and IPC namespaces (`gx-vm --enter-host`). From then on commands, files, terminals and stdio MCP servers are the host's own, as root, working in `/root`. Programs the tools use (bash, git, Firefox or Chromium for the browser tool) must be installed on the host. Stopping the computer stops what its tools started; deleting it removes only that container and leaves the host's files alone. On a `local` node the computer is a gx-vm process working in the node user's home directory.

While a node is a computer it takes no other computers, and automatic placement skips it. Delete the computer to use the node for containers again.

## Running from this repository

```bash
docker compose -f deploy/docker-compose.yml up -d postgres server
```

1. Sign up at http://localhost:8080. The first account becomes the system administrator.
2. Get a join token from **Admin › Nodes › Add node**.
3. Put the token in `deploy/.env` as `GX_NODE_TOKEN=...` and run `docker compose -f deploy/docker-compose.yml up -d node`.
4. Add a model provider under **Providers** (see [Model providers](providers.md#model-providers)). To try things without a key, add `Echo`.
5. **Agents › New agent** → **Chat**.

The compose file runs PostgreSQL 19 with pgvector (`pgvector/pgvector:pg19`).

## Upgrading PostgreSQL

Compose files before PostgreSQL 19 kept the database in a volume named `pg` on PostgreSQL 17. PostgreSQL 19 cannot open that data directly, so the new compose file uses a new volume, `pg19`, and leaves `pg` alone. To move your data over, dump it before you switch and restore it after:

```bash
# With the old compose file, while PostgreSQL 17 is still running:
docker compose -f deploy/docker-compose.yml exec -T postgres pg_dump -U genesis genesis_x > genesis_x.sql
docker compose -f deploy/docker-compose.yml down
# With the new compose file: start PostgreSQL 19 alone, restore, then start the server.
docker compose -f deploy/docker-compose.yml up -d postgres
docker compose -f deploy/docker-compose.yml exec -T postgres psql -U genesis -d genesis_x -v ON_ERROR_STOP=1 < genesis_x.sql
docker compose -f deploy/docker-compose.yml up -d server
```

Once everything works, you can remove the old volume with `docker volume rm deploy_pg` (`docker volume ls` shows its exact name).

## Troubleshooting

Look at the server's log first: `cd ~/genesis-x && docker compose logs --tail 100 server`.

**Which folder is the install?** The one the installer ran in: `~/genesis-x` of the user who ran it, so `/root/genesis-x` when it ran with `sudo`. Compose names the containers and volumes after the folder (`genesis-x-server-1`, `genesis-x_pg19`), so a `docker-compose.yml` copied into another folder of the same name takes over the same containers and database with a different `.env`: the database password and the master key no longer match. Run every command in the install folder (`docker inspect genesis-x-server-1 --format '{{index .Config.Labels "com.docker.compose.project.working_dir"}}'` shows where the running server was started), and never `docker compose down -v`, which deletes the database volume.

**`failed to bind host port 0.0.0.0:8080/tcp: address already in use`.** Another program has the port. Set `GX_PORT` and `GX_PUBLISH` to a free one ([Changing settings](#changing-settings-after-install)). `sudo ss -ltnp | grep :8080` shows who has it.

**`password authentication failed for user "genesis"`** (in the postgres log, the server restarting). `POSTGRES_PASSWORD` in `.env` is not the password the database volume was created with. If you have the old `.env`, put its value back. Otherwise set the database's password to the one in `.env`; the container's local socket needs no password:

```bash
PW=$(grep '^POSTGRES_PASSWORD=' .env | cut -d= -f2-)
docker compose exec postgres psql -U genesis -d genesis_x -c "ALTER USER genesis PASSWORD '$PW';"
docker compose up -d postgres server
```

**`master key must be 32 bytes (base64)`.** `GX_MASTER_KEY` is not a 32-byte base64 key (`openssl rand -base64 32` makes one). An empty value is the same as none: the server then uses the key file `master.key` in its data volume, and creates one if there is none.

**`the master key does not open the stored …`.** The key is not the one the stored secrets were sealed with, often because `.env` was replaced or `GX_MASTER_KEY` removed. Put back the key used before: from an old `.env`, or from the data volume when the server used the key file:

```bash
docker run --rm -v genesis-x_data:/data alpine cat /data/master.key
```

If the key is lost for good, set `GX_ALLOW_UNREADABLE_SECRETS=true` in `.env` and run `docker compose up -d server`: the server starts, and the provider keys, MCP settings and other secrets have to be entered again. Remove the setting afterwards.

**`database "genesis" does not exist`** every 2 seconds in the postgres log. The health check of compose files up to release 0.9.3 did not name the database. It is harmless; the new compose file asks for `genesis_x`.

**`database "genesis_x" has a collation version mismatch`.** The PostgreSQL image now runs on a newer C library than the one the database was created with. Harmless for Genesis X; to clear it, run `docker compose exec postgres psql -U genesis -d genesis_x -c 'ALTER DATABASE genesis_x REFRESH COLLATION VERSION;'` (and the same for `postgres` and `template1`).

**`a network with name gx-net exists but was not created by compose`.** A node on the same host created the network first. Harmless: compose uses it as it is.
