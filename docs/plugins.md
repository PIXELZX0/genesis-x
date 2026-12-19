# Plugins

A plugin packages **skills** (instructions, with any scripts and files they use) and **MCP servers** for agents. Plugins come from GitHub repositories:

- Every organization has the official repository, [PIXELZX0/genesis-x-plugins](https://github.com/PIXELZX0/genesis-x-plugins). It cannot be removed.
- Organization owners and admins add community repositories under **Plugins** (`owner/repo`, `owner/repo@ref`, or a github.com URL). Any public repository in the format below works, including Claude Code plugin marketplaces.
- Whoever can manage an agent installs plugins on it from **Plugins** or the agent's **Plugins** tab. An installed plugin is a snapshot (kept in the database), so runs never depend on GitHub. Repositories are re-read every 6 hours or with **Sync**; the agent's tab then offers **Update**.

At run time:

- The system prompt lists each skill as `plugin:skill` with its description. The `skill` tool loads one: the plugin's files are unpacked on the computer under `~/.genesis-x/plugins/<plugin>`, and the tool returns the instructions with `${CLAUDE_SKILL_DIR}` and `${CLAUDE_PLUGIN_ROOT}` (or `${GX_PLUGIN_ROOT}`) pointing there.
- MCP servers join the agent's `mcp` tool as `<plugin>:<server>` (installing such a plugin turns the MCP tool group on). stdio servers run on the default computer with the plugin unpacked; HTTP servers are called from the control plane. `${VAR}` placeholders in their configuration are settings filled in on install and stored encrypted; `${VAR:-default}` makes one optional.
- A plugin can be turned off per agent without uninstalling it.

Repository format (the same as Claude Code's):

```
.genesis-x/marketplace.json        # or .claude-plugin/marketplace.json: {"name", "plugins": [{"name", "source": "./plugins/x"}]}
plugins/x/.genesis-x/plugin.json   # optional: name, version, description, author
plugins/x/skills/<skill>/SKILL.md  # front matter: name, description
plugins/x/commands/<name>.md       # read as skills too
plugins/x/.mcp.json                # {"mcpServers": {"name": {"command", "args", "env"} | {"type": "http", "url", "headers"}}}
```

A plugin can also add **channels** with `channels` in its `plugin.json`: `{"name": {"title", "description", "command", "args", "env" | "url", "headers", "fields", "allowed_hint", "open"}}`. The server configuration is the channel's bridge; its `${VAR}` placeholders are the channel's settings, asked for when the channel is added. A bridge is an MCP server with the tools `identify`, `poll` (long poll from a cursor Genesis X keeps), `send` and, optionally, `send_file`; `plugin-authoring` describes them and the official `matrix` plugin is a complete example.

A marketplace entry may also point at another GitHub repository (`{"source": "github", "repo": "owner/repo"}`, or `url`/`git-subdir` with a github.com URL), which is fetched on install. A repository without a marketplace file but with a plugin at its root is one plugin. Private repositories and hosts other than GitHub are not supported. The official repository's `plugin-authoring` plugin documents the format in full.
