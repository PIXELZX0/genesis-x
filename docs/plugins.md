# Plugins

A plugin packages **skills** (instructions, with any scripts and files they use) and **MCP servers** for agents. Plugins come from GitHub repositories:

- Every organization has the official repository, [PIXELZX0/genesis-x-plugins](https://github.com/PIXELZX0/genesis-x-plugins). It cannot be removed.
- Organization owners and admins add community repositories under **Plugins** (`owner/repo`, `owner/repo@ref`, or a github.com URL). Any public repository in the format below works, including Claude Code plugin marketplaces.
- Whoever can manage an agent installs plugins on it from **Plugins** or the agent's **Plugins** tab. An installed plugin is a snapshot (kept in the database), so runs never depend on GitHub. Repositories are re-read every 6 hours or with **Sync**; the agent's tab then offers **Update**.
- Owners and admins can install a plugin for **the whole organization** instead (**Install for** in the install dialog; `POST /api/orgs/{org}/plugins`). Every agent then has it, agents made later too, and no agent needs picking. Plugins with accounts, such as `matrix`, start this way: install it once, then add an account on **Accounts** and pick the agent that answers it. These plugins are listed under **For the organization** on the Plugins page, where admins turn them off, update or remove them; an agent's tab shows them as *organization*. An agent's own install of the same plugin takes the organization's place for that agent, and its accounts move to it (and back when it is removed). Removing the organization's copy removes the accounts that run through it.

At run time:

- The system prompt lists each skill as `plugin:skill` with its description. The `skill` tool loads one: the plugin's files are unpacked on the computer under `~/.genesis-x/plugins/<plugin>`, and the tool returns the instructions with `${CLAUDE_SKILL_DIR}` and `${CLAUDE_PLUGIN_ROOT}` (or `${GX_PLUGIN_ROOT}`) pointing there.
- MCP servers join the agent's `mcp` tool as `<plugin>:<server>` (installing such a plugin turns the MCP tool group on; one installed for the organization brings the `mcp` tool along on every run). stdio servers run on the default computer with the plugin unpacked; HTTP servers are called from the control plane. `${VAR}` placeholders in their configuration are settings filled in on install and stored encrypted; `${VAR:-default}` makes one optional.
- A plugin can be turned off per agent without uninstalling it.

Repository format (the same as Claude Code's):

```
.genesis-x/marketplace.json        # or .claude-plugin/marketplace.json: {"name", "plugins": [{"name", "source": "./plugins/x"}]}
plugins/x/.genesis-x/plugin.json   # optional: name, version, description, author
plugins/x/skills/<skill>/SKILL.md  # front matter: name, description
plugins/x/commands/<name>.md       # read as skills too
plugins/x/.mcp.json                # {"mcpServers": {"name": {"command", "args", "env"} | {"type": "http", "url", "headers"}}}
plugins/x/hooks/hooks.json         # optional: command hooks on tool calls (Claude Code's format)
```

A plugin can also add **channels** with `channels` in its `plugin.json`: `{"name": {"title", "description", "command", "args", "env" | "url", "headers", "fields", "allowed_hint", "open"}}`. The server configuration is the channel's bridge; its `${VAR}` placeholders are the channel's settings, asked for when the channel is added. A bridge is an MCP server with the tools `identify`, `poll` (long poll from a cursor Genesis X keeps), `send` and, optionally, `send_file`; `plugin-authoring` describes them and the official `matrix` plugin is a complete example.

## Hooks

A plugin can run **command hooks** before and after the agent's tool calls, in Claude Code's format: `hooks/hooks.json`, or `hooks` in `plugin.json` (inline, or the paths of files).

```json
{
  "hooks": {
    "PreToolUse":  [{ "matcher": "read_file", "hooks": [{ "type": "command", "command": "python3 \"${CLAUDE_PLUGIN_ROOT}/hook.py\"", "timeout": 10 }] }],
    "PostToolUse": [{ "matcher": "bash|grep", "hooks": [{ "type": "command", "command": "python3 \"${CLAUDE_PLUGIN_ROOT}/hook.py\"" }] }]
  }
}
```

- `PreToolUse` and `PostToolUse` are supported; other events and other hook types (`prompt`, `http`, …) are ignored.
- `matcher` is a regular expression the whole tool name must match (none, or `*`, matches every tool). Genesis X's names (`bash`, `read_file`, `write_file`, `edit_file`, `grep`, `glob`, `mcp`, …) and Claude Code's (`Bash`, `Read`, `Write`, `Edit`, `Grep`, `Glob`, `Skill`, `Task`) both match; an `mcp` call also matches `mcp__<server>__<tool>`, e.g. `mcp__github:github__create_issue`. The input is Genesis X's own (`bash` has `command`, `read_file` has `path`, `offset`, `limit`).
- The command runs with bash on the computer the call uses (else the default computer), in the home folder, with the plugin unpacked there. `CLAUDE_PLUGIN_ROOT` and `GX_PLUGIN_ROOT` are its folder; the plugin's settings are environment variables. `timeout` is in seconds (default 30, at most 120).
- The event comes as JSON on stdin: `hook_event_name`, `session_id`, `agent`, `computer`, `tool_name`, `tool_input`, `tool_use_id`, and for `PostToolUse` `tool_response` (`output`, the text the agent would see after secrets are hidden, and `is_error`).
- The answer, as in Claude Code: exit 0 with nothing to carry on, or with a JSON object on stdout. `PreToolUse` refuses the call with `hookSpecificOutput.permissionDecision: "deny"` (`"ask"` is refused too: a plugin cannot ask a person) and `permissionDecisionReason`, or the older `decision: "block"` with `reason`; `hookSpecificOutput.updatedInput` replaces the input, and the tool policy checks the changed call again. `PostToolUse` replaces the text the agent sees with `hookSpecificOutput.updatedToolOutput` (Claude Code's `updatedMCPToolOutput` works too); `decision: "block"` with `reason` adds the reason to the result. `hookSpecificOutput.additionalContext` is added to the result for both. Exit 2 refuses the call (`PreToolUse`) or adds stderr to the result (`PostToolUse`). Any other exit, a timeout or a failure is logged and skipped: plugin hooks never stop the agent.
- Hooks run one after another in plugin order; each sees the input or output the ones before it left. A call refused by the tool policy runs no hooks.
- These hooks are separate from the agent's webhooks (Harness › Hooks), which post to URLs and run after them.

The official `context-sandbox` plugin uses them to keep large reads and command output out of the agent's context.

A marketplace entry may also point at another GitHub repository (`{"source": "github", "repo": "owner/repo"}`, or `url`/`git-subdir` with a github.com URL), which is fetched on install. A repository without a marketplace file but with a plugin at its root is one plugin. Private repositories and hosts other than GitHub are not supported. The official repository's `plugin-authoring` plugin documents the format in full.
