# Plugins

A plugin packages **skills** (instructions, with any scripts and files they use) and **MCP servers** for agents. It can also add [channels](#channels), [hooks](#hooks), [model providers](#model-providers), an [HTTP API](#http-api), and [themes, pages and page changes](#the-panel-themes-pages-and-changes) for the web panel. Plugins come from GitHub repositories:

- Every organization has the official repository, [PIXELZX0/genesis-x-plugins](https://github.com/PIXELZX0/genesis-x-plugins). It cannot be removed.
- Organization owners and admins add community repositories under **Plugins** (`owner/repo`, `owner/repo@ref`, or a github.com URL). Any public repository in the format below works, including Claude Code plugin marketplaces.
- Whoever can manage an agent installs plugins on it from **Plugins** or the agent's **Plugins** tab. An installed plugin is a snapshot (kept in the database), so runs never depend on GitHub. Repositories are re-read every 6 hours, with **Sync**, and whenever a plugin is installed or updated from them; the agent's tab then offers **Update** for plugins with a newer version.
- Owners and admins can install a plugin for **the whole organization** instead (**Install for** in the install dialog; `POST /api/orgs/{org}/plugins`). Every agent then has it, agents made later too, and no agent needs picking. Plugins with accounts (`matrix`), model providers, an API (`model-gateway`) or parts for the panel belong to the organization: they always install this way, and the dialog does not ask where. For an account, install the plugin once, then add the account on **Accounts** and pick the agent that answers it. Someone who is no admin can still put a plugin with accounts on agents they manage. These plugins are listed under **For the organization** on the Plugins page, where admins turn them off, update or remove them; an agent's tab shows them as *organization*. A plugin that is already installed shows **Settings** in place of **Install**: a window with every copy of it (the organization's and those on single agents) to turn off, update, remove or give new values, and a button to install it on more agents. An agent's own install of the same plugin takes the organization's place for that agent, and its accounts move to it (and back when it is removed). Removing the organization's copy removes the accounts that run through it.

A plugin may have any license: [NOTICE.md](../NOTICE.md) has the permission that goes with Genesis X's own AGPL.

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

## Channels

A plugin can add **channels** with `channels` in its `plugin.json`: `{"name": {"title", "description", "command", "args", "env" | "url", "headers", "fields", "allowed_hint", "open"}}`. The server configuration is the channel's bridge; its `${VAR}` placeholders are the channel's settings, asked for when the channel is added. A bridge is an MCP server with the tools `identify`, `poll` (long poll from a cursor Genesis X keeps), `send` and, optionally, `send_file`; `plugin-authoring` describes them and the official `matrix` plugin is a complete example.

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

## Model providers

A plugin can offer **model providers**: APIs Genesis X has no kind of its own for. They are described by data alone, in `providers` of `plugin.json` (inline, or the path of a JSON file); no code of the plugin runs. Install the plugin for the whole organization, then admins find its providers under **Providers › Add provider › From plugins** and add each with a key. From there on it is a provider like any other: agents, model rules, fallbacks, limits and usage work with it.

```json
{
  "name": "acme-models",
  "version": "1.0.0",
  "providers": {
    "cloud": {
      "title": "Acme Cloud",
      "description": "Acme's hosted open models, billed to your Acme account.",
      "api": "chat",
      "base_url": "https://api.acme.ai/v1",
      "headers": { "X-Client": "genesis-x" },
      "key": { "label": "API key", "placeholder": "acme-…", "help": "From acme.ai › Settings › API keys." },
      "models": ["acme-small", { "id": "acme-large", "context_window": 262144, "max_output": 32768 }],
      "reasoning": "reasoning_content",
      "effort": { "low": "low", "medium": "high", "high": "high", "xhigh": "max", "max": "max" }
    }
  }
}
```

Every field is optional.

| Field | Meaning |
|---|---|
| `title`, `description` | What people see under Add provider (the title defaults to the provider's name) |
| `api` | The format the API speaks, and the path under `base_url`: `chat` (default; OpenAI Chat Completions, `/chat/completions`), `responses` (OpenAI Responses, `/responses`), `anthropic` (Messages, `/v1/messages`) or `gemini` (`/models/{model}:streamGenerateContent`) |
| `base_url` | An http(s) URL. Leave it out when every customer has an address of their own: it is then asked for. Admins can always set another one with **Custom endpoint** |
| `headers` | Sent with every request. `${API_KEY}` stands for the key; it is the only placeholder. When a header uses it, the key is sent there alone. Otherwise it goes where the format has it: `Authorization: Bearer` (`chat`, `responses`), `x-api-key` (`anthropic`) or `x-goog-api-key` (`gemini`) |
| `key` | How the key is asked for: `label`, `placeholder`, `help`, and `required` (default `true`) |
| `models` | Model ids, or objects with `id`, `context_window` and `max_output`. They fill the provider's model menu when the admin names none; the limits count where the API's own list gives none |
| `models_path` | Where the model list is under `base_url`: `/models` by default, `/v1/models` for `anthropic`. `false` when the API has none; **Test** then sends a short request to the first model |
| `reasoning` | `chat` only: the field in which the API wants a reply's earlier reasoning back, `reasoning_content` or `reasoning`. Without it reasoning is shown but not sent back |
| `effort` | `chat` only: `true` sends the agent's effort as `reasoning_effort`, an object translates it (an effort it leaves out is not sent). Without it none is sent. The other formats send effort their own way |
| `body` | `chat` and `responses` only: fields added to every request body |

- Only the organization's copy of a plugin offers providers, because providers and their keys belong to the organization. A copy installed on single agents does not.
- The key is stored encrypted with the provider, not with the plugin. It is sent to the address the installed version names, so read what changed before you **Update** a plugin whose repository you do not control.
- A provider follows its plugin: an update changes the address and format for it too. While the plugin is turned off, or when a new version no longer has the provider, runs on it fail with an error that says so (model rules and fallbacks move on).
- A plugin cannot be removed while the organization has providers from it; delete those first.
- They are for chat models. Embeddings and speech need a built-in provider.
- In the API: `GET /api/orgs/{org}/plugin-providers` lists what is offered, and `POST /api/orgs/{org}/providers` takes `"kind": "plugin"` with `plugin_id` and `plugin_provider`.

## HTTP API

A plugin can add an **HTTP API** to Genesis X with `api` in its `plugin.json` (inline, or the path of a JSON file). Install the plugin for the whole organization; its routes are then at `<public URL>/api/orgs/{org}/plugin-api/{plugin}/…`. The **API** button under **Plugins › For the organization** shows the address and the routes, and there admins pick the computer the API runs on.

```json
{
  "name": "acme-crm",
  "version": "1.0.0",
  "api": {
    "title": "Acme CRM",
    "description": "Your CRM's contacts, for your own apps and forms.",
    "command": "python3",
    "args": ["${GX_PLUGIN_ROOT}/api.py"],
    "env": { "CRM_TOKEN": "${CRM_TOKEN}" },
    "workers": 2,
    "routes": [
      { "method": "GET", "path": "/contacts/{id}", "description": "One contact" },
      { "method": "POST", "path": "/contacts", "description": "Add a contact", "access": "admin" },
      { "method": "POST", "path": "/webhook", "description": "New leads from the website", "access": "public" }
    ]
  }
}
```

| Field | Meaning |
|---|---|
| `command`, `args`, `env` or `url`, `headers` | The server that answers: an MCP server, as in `.mcp.json`. A stdio one runs on the computer an admin picks, an http one is called from the control plane. `${VAR}` placeholders are settings filled in at install |
| `workers` | Processes of a stdio server, 1 (default) to 8. Each answers one request at a time and shares no memory with the others |
| `routes` | At least one, at most 100, tried in order. `method` may be `ANY`; `{name}` in `path` takes one segment, a last `{*rest}` the rest. `"GET /contacts"` is short for method and path |
| `access` | Who may call a route, or all of them when set next to `routes`: `member` (default), `admin` or `public` |
| `use` | On a route: Genesis X answers it instead of the plugin's server (below) |

The server has one tool, `request`. It gets `method`, `path`, `route` (`"GET /contacts/{id}"`), `params`, `query`, `query_string`, `headers`, `body` (text exactly as sent, or null with `body_base64`), `caller` (`user_id`, `name`, `role`, `via`; null on an open public route) and `base_url`. It returns `{"status", "headers", "body"}`, where an object or list becomes JSON and a string text, or `body_base64` for bytes.

- Callers send an API key (`Authorization: Bearer`) or are signed in to the panel. The key scope **Plugin APIs** (`apis`) allows these routes and nothing else, so give that one to other services.
- A `public` route needs a sign-in like the others until an admin turns on **Open the public routes**. An update that adds public routes does not open the new ones. An open route is called by anyone: the plugin has to check the sender, for example by a signature over `body`.
- The plugin never sees the caller's cookies or Genesis X API key. Of its response headers only common ones pass (no `Set-Cookie`), and its pages run in a sandbox apart from the panel.
- Requests are at most 5 MB, and an answer takes at most 120 seconds. One API works on 32 requests at a time; more get a 503. A failure of the plugin is a 502, whose reason only signed-in callers see. Answers are not streamed.
- The server starts with the first request. A new version, setting or computer replaces it.

### The organization's models

A route with `use` is answered by Genesis X with the organization's providers, in OpenAI's format. An API of only such routes needs no server and no computer, answers stream, and provider keys do not leave Genesis X. These routes cannot be `public`.

| `use` | Method | Answers as OpenAI's |
|---|---|---|
| `openai.models` | `GET` | `/v1/models` |
| `openai.model` | `GET` | `/v1/models/{model}`. The path needs a parameter; `{*model}`, because names have slashes |
| `openai.chat_completions` | `POST` | `/v1/chat/completions` |
| `openai.responses` | `POST` | `/v1/responses` |
| `openai.embeddings` | `POST` | `/v1/embeddings` |

The official `model-gateway` plugin is this and nothing more: install it, make a key with the scope **Plugin APIs**, and point an OpenAI client at `<address>/v1`.

- `model` is `<provider>/<model>`, `rule/<name>` for a [model rule](providers.md) (chat only), or a model id alone when a provider lists it. The response header `x-gx-model` names the model that answered.
- Streaming, tools, `tool_choice`, `parallel_tool_calls`, `stop`, JSON formats (`json_object`, `json_schema`), `reasoning_effort` and token limits work with every provider.
- `temperature`, `top_p`, the penalties and `seed` go to providers that have them. When a model refuses one, it is asked again without them. A model that takes no JSON format is asked for it in words, and then the answer is not guaranteed to match.
- Pictures are `data:` URLs or public web addresses, which Genesis X fetches (PNG, JPEG, GIF or WebP, 20 MB each, 20 per request).
- The Responses API stores nothing: send the whole conversation in `input`. `previous_response_id`, `background` and OpenAI's own tools (web search and so on) are refused. With `"include": ["reasoning.encrypted_content"]` a model's reasoning can be sent back with the conversation.
- Embeddings take texts, not lists of tokens, and `dimensions` only when it is what the model gives anyway. Their token counts are estimates.
- `n` above 1, sound and files are refused.
- Calls keep to the provider's limits and count toward its usage, but not toward an agent's token budget.

## The panel: themes, pages and changes

A plugin can add to the web panel with `panel` in its `plugin.json` (inline, or the path of a JSON file). Install the plugin for the whole organization; a copy on single agents does not change the panel. The iOS and Android apps do not show any of this.

```json
{
  "name": "acme-crm",
  "version": "1.0.0",
  "panel": {
    "themes": {
      "brand": {
        "title": "Acme",
        "description": "Our colours",
        "css": "themes/brand.css",
        "html": "themes/layout.html",
        "pages": { "/agents": { "css": "themes/agents.css", "html": "themes/agents.html" } }
      }
    },
    "pages": {
      "deals": { "title": "Deals", "icon": "briefcase", "html": "pages/deals.html" },
      "open": { "title": "Open deals", "html": "pages/open.html", "menu": false, "block": true }
    },
    "changes": {
      "css": "changes/all.css",
      "pages": { "/skills": { "html": "changes/skills.html" } }
    }
  }
}
```

- **`themes`** are listed under **Themes**, where people pick one. See [Themes](themes.md) for what their CSS and HTML can do.
- **`changes`** are CSS and HTML in the same form, on for everyone while the plugin is on. Several plugins' changes to a page go around each other in the plugins' order, and the theme's go around those.
- **`pages`** are new pages at `/p/<plugin>/<name>`, with scripts of their own.

`css` and `html` name files in the plugin. `url(…)` in CSS and pictures in HTML are relative to their file and can only be files of the plugin or `data:` URLs.

| Field of a page | Meaning |
|---|---|
| `title`, `description`, `icon` | How the navigation and the dashboard show it. Icons are those of widgets, such as `briefcase`, `chart`, `users` |
| `html` | The page. Scripts, styles and pictures next to it load by relative address |
| `access` | `member` (default) or `admin`: who sees it. The files themselves are not secret; keep data behind the plugin's API |
| `menu` | Whether the navigation lists it (default `true`) |
| `block` | Whether people can add it to their dashboard (default `false`) |
| `height` | Its height there in pixels; without one it is as high as its content |

A page runs in a sandboxed frame with an origin of its own: it has no cookies, and cannot reach the panel or Genesis X's API. `<script src="/plugin-page.js"></script>` gives it the theme's colours as CSS variables (`var(--color-bg)`, …) and `gx`:

| | |
|---|---|
| `await gx.ready` | The context: `{user, org, lang, path, page, scheme, vars}`; `path` is what follows the page's address |
| `gx.api(path, {method, body})` | Calls the plugin's own [HTTP API](#http-api) as the person who is signed in. An object as `body` goes as JSON. Gives `{ok, status, headers, data, text, bytes}` |
| `gx.navigate(path)` | Opens a page of the panel |
| `gx.onContext(f)` | Calls back when the theme, the language or `path` changes |

Load the script with a plain tag, not later from other scripts: the connection is made while the page loads, and belongs to the document the frame starts with. A page that sends the frame to another document loses `gx`, so change what is shown with scripts, or with `gx.navigate('/p/<plugin>/<name>/…')`.

A marketplace entry may also point at another GitHub repository (`{"source": "github", "repo": "owner/repo"}`, or `url`/`git-subdir` with a github.com URL), which is fetched on install. A repository without a marketplace file but with a plugin at its root is one plugin. Private repositories and hosts other than GitHub are not supported. The official repository's `plugin-authoring` plugin documents the format in full.
