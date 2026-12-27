<picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/logo/logo.svg">
  <img alt="Genesis X" src="design/logo/logo-dark.svg" height="48">
</picture>

# Genesis X

A Rust platform for building and running many AI agents. **Every tool an agent uses runs on a computer.**
A computer is an isolated container on one of several hosts (nodes), or a whole node. There is no limit on the number of computers.

```
Browser (React panel) ──HTTP/WS──► gx-server ─ PostgreSQL
                                    │  API · auth/RBAC · agent runtime · scheduler · LLM
                                    ▲  WebSocket (nodes dial the server, so they can sit behind NAT)
                              gx-node (one per host) ── docker/podman ── computer ── gx-vm
                                                                          shell · files · browser(CDP)
                                                                          desktop(xdotool) · PTY · VNC · MCP(stdio)
```

| crate | Role |
|---|---|
| `gx-server` | Control plane. REST/WS API, session-cookie and API-key auth, organization/team RBAC, task queue (Postgres `SKIP LOCKED`), agent loop, cron, webhooks, and the panel (embedded `web/dist`) |
| `gx-node` | Node daemon. Creates computers through a `VmProvider` (docker, podman, `local` for development) and relays requests and terminal/VNC streams over a single WebSocket to the server |
| `gx-vm` | Daemon on each computer: exec, files, browser, desktop, PTY, VNC bridge, stdio MCP |
| `gx-llm` | Model clients. Streams the Anthropic Messages, OpenAI Chat Completions and Responses, Gemini generateContent and Bedrock Converse formats, and picks the endpoint and auth for each provider (see [Model providers](docs/providers.md)) |
| `gx-proto` | Messages shared by server, node and guest |

## Install

On a Linux host (Docker is installed if it is missing):

```bash
curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh | sh
```

Run from a terminal, it asks where the panel listens, the URL people open it at, and whether to run a node on this host too. To answer in advance, put settings in front of `sh`:

```bash
curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh | \
  GX_PORT=4567 GX_PUBLIC_URL=https://gx.example.com GX_LOCAL_NODE=1 sh
```

It installs into `~/genesis-x` and starts PostgreSQL and the control plane. Then:

1. Open the panel and sign up. The first account becomes the system administrator.
2. Add a node to run computers on: **Admin › Nodes › Add node** shows the command for another host. `GX_LOCAL_NODE=1` runs one on this host.
3. Add a model provider under **Providers** ([Model providers](docs/providers.md)).
4. **Agents › New agent** → **Chat**.

Settings and secrets are in `~/genesis-x/.env` (`/root/genesis-x/.env` when the script ran with `sudo`). **Back it up**: `POSTGRES_PASSWORD` and `GX_MASTER_KEY` cannot be made again. To change a setting, edit `.env` and run `docker compose up -d postgres server` in that folder. The install updates itself once a day, and **Admin › Updates** updates it on demand.

[docs/install.md](docs/install.md) covers every setting, changing the URL or port, reverse proxies, updates, nodes, running from this repository and troubleshooting.

## Documentation

| | |
|---|---|
| [Installing and running](docs/install.md) | Install script, settings, updates, nodes, PostgreSQL upgrades, troubleshooting |
| [Configuration](docs/configuration.md) | gx-server's environment variables |
| [Agents](docs/agents.md) | Core rules, permissions, tool groups, memory, and the harness: prompts, approvals, skills, subagents, messages, artifacts, widgets, channels, hooks |
| [Passkeys, vault, buckets and email](docs/integrations.md) | Sign-in with passkeys, the vault, S3 buckets, copying between computers, SMTP and mail hosts |
| [Model providers](docs/providers.md) | Supported providers, their secrets, and speech |
| [Plugins](docs/plugins.md) | Skills and MCP servers from GitHub repositories |
| [Themes](docs/themes.md) | How the web panel looks: themes in CSS and HTML, and the dashboard |
| [External API](docs/api.md) | Running agents with an API key, webhooks, live events |
| [Images](docs/images.md) | Container images, the browser in computers, building images |
| [Development](docs/development.md) | Running from source, tests, current limitations |
| [Public page](site/README.md) | The Genesis X page on GitHub Pages: its text, build and publishing |
| [iOS, iPadOS, macOS and watchOS app](ios/README.md) | Building and installing the Apple apps |
| [Android app](android/README.md) | Building the Android app and its signed release APK |
| [Firefox and Chrome extension](web/extension/README.md) | Chat beside any page, and agents in your own browser |

## License

Copyright (C) 2026 PIXELZX Inc. Genesis X is under the [GNU Affero General Public License, version 3](LICENSE) (`AGPL-3.0-only`): you may use, change and share it, and whoever offers a changed version over a network offers its source too.

Plugins, themes and other works that use only the documented interfaces may have any license. The Genesis X name and logo are not included. [NOTICE.md](NOTICE.md) has both in full.

Contributions are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). Pull requests need the [Contributor License Agreement](CLA.md).
