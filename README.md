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
| `gx-llm` | Model clients. Streams the Anthropic Messages, OpenAI Chat Completions and Responses, Gemini generateContent and Bedrock Converse formats, and picks the endpoint and auth for each provider (see [Model providers](#model-providers)) |
| `gx-proto` | Messages shared by server, node and guest |

## Core rules

- An agent needs **at least one computer** to be created or run. There is no maximum. The last computer cannot be detached or deleted.
- A computer is one of two kinds:
  - **Container** (the default): an isolated container with a size (vCPU, memory) and an image, placed on the least-loaded node that fits.
  - **Whole node**: the node itself is the computer. Tools run as root directly on the host, with no isolation and no limits, and the node runs no other computer. Only the system administrator can create one, on a node that runs no computers and runs a release that supports it. See [Using a whole node as a computer](#using-a-whole-node-as-a-computer).
- The code, the API and the database still call computers VMs (`/api/orgs/{org}/vms`, `vm_id`, the `vms` table).
- Every agent appears as one of eight characters (`character`: `exi`, `nova`, `puff`, `dew`, `tofu`, `mochi`, `boo` or `bean`) in the panel and the iOS app. A new agent gets the one the organization uses least; change it, and its color (`character_color`, `#rrggbb`, or null for the character's own), on the agent's Settings tab.
- Every agent picks the computer each tool call runs on with the `computer` parameter, and `list_computers` shows what is attached. A call without `computer` runs on the default computer.
- Per-agent permissions:
  - `vm_create`: creates new container computers within the team quota (`create_computer`) and attaches them to itself.
  - `vm_destroy`: deletes only computers it created (`destroy_computer`).
  - `mcp_add`: attaches MCP servers to itself (`mcp_servers` with `add`), usable through `mcp` in the same run, and removes only the ones it added. An http server must resolve to public addresses only (checked on every call, without following redirects), so an agent cannot point the control plane at its own network; a stdio server runs on the agent's default computer. Up to 20; they are marked *added by the agent* in the MCP servers tab.
  - `vault_save`: saves the logins it signs up with (`credentials` with `generate`) and the passkeys sites create to the vault, in its team, given to itself. See [Vault](#vault).
  - `schedules`: makes cron schedules that run itself (`schedules` with `create`), and changes or deletes only the ones it made; it can list the others. Schedules it makes run at most every 5 minutes, up to 20 of them; they are marked *made by the agent*.
- Agents can also write skills, as drafts or directly, when the Skills tab allows it (**Skill writes**).- Tool groups: `shell` (bash), `files` (read/write/edit/glob/grep, and `transfer_file` to copy between its computers; see [Copying between computers](#copying-between-computers)), `browser` (and `request_takeover`), `desktop` (computer, and `request_takeover`), `mcp`, `memory`, `email` (`send_email` through an organization mail server, and `read_email` when that server's mailbox may be read; see [Email (SMTP)](#email-smtp)), `vault` (`credentials`, `request_secret`, and vault API keys in `bash`; see [Vault](#vault)), `storage` (`s3`, on the buckets the agent shares with other agents; see [Buckets (S3)](#buckets-s3)), `device` (`calendar`, `reminders`, `location`, `contacts`, `apple_music` and `health` on the iPhone of the person the agent works for; see [Agent access in ios/README.md](ios/README.md#agent-access)).
- Memory (the `memory` tool group) gives an agent three things that last across sessions:
  - **Long-term memory**: one document of at most 10,000 characters, placed whole in the system prompt. The agent edits it with `long_term_memory` (`view`, `write`, `edit`, `append`); people edit it in the agent's **Memory** tab. The memory section of the system prompt is built when a session's first run starts and kept for the whole session, so changes apply from the next session.
  - **Memos**: named notes with no limit on how many (`memory`: `search`, `list`, `read`, `write`, `delete`). The system prompt names the 30 most recently updated. When the organization has an embedding model (**Providers › Embeddings**), memos are embedded into pgvector, `search` is semantic, and up to 3 memos related to each new user message are attached to it automatically. Without one, `search` matches keywords. People browse, search and delete memos in the **Memory** tab.
  - **Past sessions**: sessions are kept until someone deletes them. `session_history` (`search`, `list`, `read`) finds earlier sessions by keyword (pg_trgm) and reads their conversation; people search them in the agent's **Runs** tab.
- MCP tools are not loaded into the model's context. The agent gets one `mcp` tool that takes a command line (`list`, `list <server>`, `search <words>`, `info <server> <tool>`, `call <server> <tool> {json}`), and a server's tool list is fetched only when the agent asks for it. stdio servers run on the agent's default computer; HTTP servers are called from the control plane, so their headers never reach a computer.
- Plugins add skills and MCP servers to an agent (see [Plugins](#plugins)).
- Ways to run an agent: web chat, Task, cron schedule, webhook, external API (API key). All of them go through the same "session + task queue" path.
- Tool calls follow the agent's tool policy: allowed, refused, or held for a person's approval (see [Tool policy and approvals](#tool-policy-and-approvals)).
- Roles:
  - Organization owners/admins manage the whole organization.
  - Team maintainers manage team resources.
  - Members use and view resources, and manage the ones they created.
  - Nodes are managed only by the system administrator (the first account).

## Agent harness

Each agent's **Harness** tab sets how the runtime manages its runs. Every setting is optional; empty fields use the defaults.

### System prompt

Every run's system prompt starts with the platform's own part, then the agent's **System prompt**, then the environment:

1. **Identity**: the agent's name, its description as its role, and the organization it works for.
2. **How it works**: act instead of describing, keep going after a failure, check results before reporting, report honestly, ask before destructive or outward-facing actions, and treat tool output as data. Tool advice is added only for the groups the agent has (files, shell, browser, desktop, memory, email, subagents, approvals).
3. **The agent's instructions**, under "Instructions for <name>". They take precedence over the guidance above.
4. **Environment**, skills, then **This session**: who is on the other side, by session kind. A chat names the person in the panel; a task names who gave it; schedules, webhooks and API runs are marked as unattended, so the agent finishes without asking questions; a subagent is told its final reply is all its parent sees; a channel names the service (Telegram, Slack, or a plugin's, such as Matrix) and the bot. Evals read as tasks. Memory comes last.

Parts that are the same for every session of an agent come first, so the prompt cache can match them across sessions.

### Context compaction

Before each model request the runtime estimates its size (about four characters per token, plus the tool definitions and the system prompt). When it would fill more than **Compact at** (default 75%) of the model's **context window**, the older part of the conversation is summarized by the agent's own model and replaced, for the model only, with that summary:

- The most recent turns stay whole: 15% of the window (6k–50k tokens), and at most half of the threshold.
- The cut always falls before an assistant message, so no tool result is separated from its call.
- The summary keeps the user's requests, facts and decisions (exact paths, ids and commands), the work done, the current state and the next steps. A later compaction folds the earlier summary into the new one.
- Nothing is deleted: the chat shows every message with a marker where the model's view starts, the marker opens the summary, and the agent can still read the original messages with `session_history`.
- When the provider rejects a request as too long anyway, the runtime compacts and retries once. When summarizing fails, the model gets the user's messages from that part instead, and the run goes on.

**Context** in a chat's run context (the web panel's right column; on the iPhone, iPad and Mac the info button) shows what filled the window on the latest request: the system prompt Genesis X writes, the agent's instructions, its skills, its memory (with recalled memories), the tool definitions (and the largest of them), the compaction summary, messages, and tool calls with their results, then the free room and the **compaction buffer**, the part above **Compact at** kept free so compaction can run before the window is full. The counts use the same estimate as compaction, and it names the prompt tokens the provider counted. The runtime saves it on the session (`context` in `GET /api/sessions/{id}`) and sends it as a `context` event after each model call.

The context window is guessed from the model id (Claude 200k, GPT-5 400k, GPT-4.1 and Gemini 1M, others 128k); set it for models the panel does not know.

### Tool policy and approvals

**Tool policy** rules decide what each tool call may do: **allow** it, **ask** a person first, or **deny** it. Rules are checked in order and the first whose tool (a name, or `*`) and pattern match decides; **Everything else** (default allow) decides the rest. A pattern is a glob (`*`, `?`) over what the call is about:

| Tool | Pattern matches |
|---|---|
| `bash` | the command |
| `read_file`, `write_file`, `edit_file`, `glob`, `grep` | the path |
| `send_email` | each recipient (to, cc, bcc); the strictest decision wins |
| `read_email` | the action, with the folder and uid for `read` and `mark` (`read INBOX 42`) |
| `mcp` | the command line, e.g. `call github create_issue` |
| `browser` | the URL for `navigate`, otherwise the action |
| `credentials` | the action and the item, or the site for `generate`, e.g. `fill GitHub`, `passkey`, `generate https://shop.example` |
| `create_computer`, `destroy_computer` | the computer's name |
| `mcp_servers` | the action, name and URL or command, e.g. `add github https://…` |
| `schedules` | the action and the schedule's name or id, e.g. `create daily-report` |
| `s3` | the action, bucket and key or folder, e.g. `upload reports/q3/summary.pdf`, `delete reports/*` |
| `message` | where it goes: the agent's name or the session's id. A message to whoever the agent talks with (no `to`) and the session list are allowed whatever the rules say, like a reply |
| `request_secret` | the kind and the name asked for, e.g. `api_key OpenAI`, `login GitHub` |
| `request_takeover` | the computer's name (empty for the default computer) |

On a whole-node computer, commands that would wipe the host (`rm -rf /`, `mkfs`, writing to a disk device, a fork bomb) are refused whatever the rules say.

A call that asks stops its turn before any of the turn's calls run. The session becomes **waiting** and gives its worker back; the call shows in the chat with **Approve** and **Deny**, and in **Approvals**, the organization's inbox (the sidebar counts what you can decide). People who manage the agent decide; every decision goes to the audit log. Once every waiting call is decided the run continues: approved calls run, and the agent is told about the others. Replying in the chat instead denies what waits, and so does **Stop**. Calls nobody decides within **Wait for a decision** (default 30 minutes) are denied. **Unattended runs** set to **Deny** refuses such calls right away in schedules, webhooks and API tasks.

### Asking a person: secrets and the screen

Some things an agent cannot do alone. Two tools let it ask the person it works for, and the run waits for the answer like a call waiting for approval (the session is **waiting**, the request shows in the chat and in **Approvals**, and nobody answering within **Wait for a decision** declines it):

- **`request_secret`** (the **Vault** tool group): the agent asks for a login or an API key it was not given, with a name, a reason and, for a login, the sites it is for. The chat shows a form: enter the username, password, one-time code setup key and sites, or the API key and its environment variable, or pick an item you manage from the vault (which asks to open the vault first). The secret is saved to the vault, sealed, as your own item unless you choose the agent's team or the organization, and given to the agent; it then signs in with `credentials` and passes the key in bash's `secrets`, never seeing the value. Saving a new item does not need the vault open, since it shows nothing. The agent learns only the item's name, sites and username, and is told never to ask for a secret in the chat; the Telegram and Slack channels say to enter it in the panel.
- **`request_takeover`** (the **Browser** or **Desktop** tool group): for a step only a person can do, such as signing in when the agent has no login, a CAPTCHA, a code sent to a phone or an approval on another device. The agent opens the page, then hands over the computer's screen with a reason. The chat shows the computer's live desktop, which you use with your mouse and keyboard (full screen from its corner), then press **Done, hand it back**, with a note for the agent if you like. The agent gets the note and a screenshot of the desktop as it is now, and goes on in the same browser, signed in. The computer needs a desktop (a desktop image); on one without, the call fails at once and the agent is told so.

People who manage the agent answer these requests; while a takeover waits, they get its computer's screen through `/api/approvals/{id}/vnc` even without managing the computer. Answers go to the audit log (`secret.give`, `secret.decline`, `takeover.screen`, `takeover.done`, `takeover.decline`). Subagents, agents written to by other agents, evaluation runs, and unattended runs set to **Deny** cannot wait, so these calls fail there with a reason. The policy can still deny either tool, and a rule that asks about one is answered by answering the request. Over the API, decline with `POST /api/approvals/{id}` (`{"approve": false}`), finish a takeover with `{"approve": true}`, and answer a secret with `POST /api/approvals/{id}/secret` (`{"secret", "username", "totp", "sites", "env_name", "name", "scope", "team_id"}`, or `{"item_id"}`).

### Model fallbacks and budgets

**Model fallbacks** list other providers and models (up to five) to try when the agent's own fails with a rate limit (429), a server error or overload (5xx), an authentication or billing error (401–403), an unknown model (404) or a network error. A request the provider rejected as malformed or too long is not retried elsewhere. The run tries each fallback in order and stays on the one that worked; the next run starts with the agent's own model again. Text already streamed from the failed attempt is withdrawn in the chat.

**Budgets** stop a run with an error when it reaches a limit:

| Limit | Default | Counts |
|---|---|---|
| Turns per run | 200 | model responses in one run |
| Tokens per session | none | input plus output tokens of the conversation |
| Tokens per day | none | input plus output tokens of the agent per UTC day, across all sessions |

The Harness tab shows how many tokens the agent used today.

### Prompt caching

Each request of a session starts with the same bytes: the agent's instructions, its tools, the memory it started with and the earlier turns. Memories recalled for a message are kept with that message, so later requests repeat them instead of dropping them, and the prefix only grows. Providers that cache prompts read that prefix back at a fraction of the input price:

| Provider | How |
|---|---|
| Anthropic, Anthropic on Vertex | a cache marker on the instructions, plus automatic caching of the conversation on the first-party API |
| Bedrock (Claude and Nova models) | cache points after the instructions and after the latest message |
| Gateways, for Claude models | a cache marker on the instructions |
| OpenAI models (Responses, ChatGPT, gateways) | `prompt_cache_key` set to the session, so its requests reach the same cache |
| Gemini | implicit caching, nothing to send |

**Keep cached prompts** on the Harness tab sets the cache lifetime where the marker takes one (Anthropic and gateways to Claude): 5 minutes (the default) or an hour. An hour costs more to write and pays off when turns are more than five minutes apart, as in chats, approvals and steering. Each session's details show the share of its input tokens read from cache, the Runs tab shows it per run, and the Harness tab shows the agent's last 7 days. The date in the instructions changes at midnight UTC, which starts a new cache once a day.

### Skills

**Skills** (sidebar) is the organization's library of instructions for kinds of tasks, in the SKILL.md format: a name, a description saying when to use the skill, and Markdown instructions. An agent's prompt lists only the name and description of each skill it sees (about 40 tokens each); when a task matches, the agent loads the full text with the `skill` tool. Org admins write skills, import a SKILL.md file (front matter with `name` and `description`), export them, and delete them. Skills are single files; put scripts they need on the agent's computers.

On an agent's **Skills** tab, choose whether it sees **All** published skills or only the **Chosen** ones, and whether it may write skills:

| Agent may write skills | What happens |
|---|---|
| Off (default) | The agent only reads skills. |
| Draft | New skills are drafts, and changes to a published skill are proposals. Both wait under **Drafts** until an admin or someone who manages the agent publishes or discards them. |
| Publish | New skills and changes take effect at once, for every agent that uses the skill. |

The prompt asks such an agent to save what worked after a task that took several attempts or after a correction.

**Learn from hard sessions** (on the same panel, once the agent may write skills) does this without relying on the agent to remember. When a session has been quiet for 10 minutes and was hard (8 or more tool calls, or 2 or more failed calls), the agent's model reads it, with the skills it loaded, and writes at most two skills: a new one with the steps, commands, pitfalls and checks that worked, or a fix to a skill that let it down. Sessions where the agent already wrote a skill, easy sessions, subagent sessions and evals are skipped, and most hard sessions still yield nothing. What it writes follows **Agent may write skills**: drafts wait under **Drafts**, or they are published at once. A learned skill is tagged *learned* and links to the session it came from. Review tokens count toward the agent's daily budget. Each load counts as a use; **Unused** lists published skills no agent loaded in 30 days, as candidates to update or delete. Skill changes by people and agents go to the audit log.

### Plans

Every agent has `update_plan`. For work with three or more steps, the agent sets the goal and breaks it into steps (pending, in progress, done or blocked, each with an optional note), and sends the whole plan again whenever a step changes. The chat shows the plan at the top of the run context, with the goal, a progress bar and the checklist, and updates it live; on the iPhone it is a bar under the conversation header that opens into the checklist. The tool's result tells the model how far along it is and what comes next. Plans touch nothing outside the session, so the tool policy never holds them up. `GET /api/sessions/{id}` returns the plan as `plan`, and the session's event stream sends `{"type": "plan", "plan": …}` on every change.

### Subagents

Turn on **Delegate tasks** on the Harness tab and the agent gets a `delegate_task` tool: it hands a self-contained task to a subagent with a fresh context and waits for the answer, which becomes the tool's result. Several calls in one turn run in parallel (up to 4 per session). A subagent is a copy of the agent, or one of the **other agents it may delegate to**, running on that agent's computers.

A subagent gets only the tool groups the call asks for (never more than its agent has), cannot create or destroy computers, write skills or delegate again, and refuses calls its policy would hold for approval, so the parent can make them instead. It stops at **Turns per subagent** (default 30) or **Tokens per subagent**; its tokens count toward its agent's daily budget. Stopping the parent stops its subagents.

In the chat a delegated task shows its progress and answer, with a link to the subagent's own session (read-only; subagent sessions are not listed under Conversations).

`delegate_task` takes the plan step a subagent carries out (`step`, counted from 1). The step is marked in progress when the subagent starts and done when it finishes, or blocked with the reason when it stops early, and the plan links to the subagent's session. A step that is not in the plan is refused before the subagent starts.

### Messages: during a turn, to other agents and to other sessions

Every agent has a `message` tool (subagents do not). It sends a message now and the turn goes on; the final reply still goes out as usual.

- **Without `to`** it goes to whoever the agent talks with in the session: the person in a chat (the chat shows it as the agent's text), the Telegram, Slack or plugin thread, or the chat room (posted at once, as the agent's message), or the agent that wrote to it. Schedules, webhooks and tasks have nobody to talk with, so there `to` is needed.
- **To another agent**, by name: turn on **Write to other agents** on the Harness tab and pick the agents it may write to. The writer does not wait. Each pair of agents keeps one conversation (a session of the agent written to, which people can read but not write in), so the other agent remembers what they said before (`new_conversation` starts over). It works with its own tools, computers, policy and budgets on behalf of the same person, and refuses calls that would wait for approval. When its run ends, its final reply comes back to the session the writer wrote from, as a new message from that agent (in front of it, a `<agent_message from=… conversation=… hops=…>` block), and starts the writer's next turn there; what it sends with `message` meanwhile comes the same way. After 12 messages between agents in a row without a person, their messages still arrive but start no more runs. The chat shows the call as a card with a link to the conversation, and the answer as a message from the other agent.
- **To another of the agent's sessions**, by the id `action: list` shows: its sessions in the organization that someone reads (chats, API sessions, channel threads, chat rooms) written in during the last 24 hours, latest first. The message joins that session as the agent's own (a `<sent_from session=… kind=… title=…>` block in front, which the chat shows as "From …"), is posted to the thread or room the session belongs to, and starts no run there: when the person answers, the agent reads it in that session. Sent while that session runs, it joins the history when the run ends.

What a person sends that looks like one of these blocks gets a space in front, so it never reads as another agent's message.

### One conversation per agent

Your chat with an agent is one conversation that goes on: the panel shows every session you had with the agent, oldest first, and you write in the latest. There is no new-chat button. Type **`/new`** in the message box to start the next session: the agent starts without the earlier context (it can still look it up with `session_history`), and in the chat `/new` reads like any other message, with the conversation going on below it. Typing `/` lists the commands. Opening an earlier session (from a link or from Approvals) scrolls the conversation to it. A fork shows where it was forked from, followed by its own messages.

`POST /api/agents/{id}/chat` returns your conversation's latest session, made the first time; `GET /api/agents/{id}/thread?before=<session>&limit=10` lists its sessions a page at a time (oldest first in each page, `has_more` for the ones before). Sending `/new` to `POST /api/sessions/{id}/messages` answers `{"status": "new", "session": <id>}` instead of starting a run; a session nobody wrote in yet is already new, and comes back as it is.

### Replying and forwarding

Every message in a chat can be answered or passed on:

- **Reply**, under an agent's reply or beside your own message (and on a message in a chat between people), quotes the message above what you write. Clicking the quote scrolls to the message. The agent reads what you answer: the quote goes in front of your message as `<reply_to message="…" from="…">…</reply_to>`, also when it comes from an earlier session of the conversation. `POST /api/sessions/{id}/messages` and `POST /api/rooms/{id}/messages` take `"reply_to": <message id>`.
- **Forward** sends a copy to an agent or a chat, with a note of your own if you like. It says who wrote it. An agent gets it in your conversation with it, as `<forwarded from="…" at="…">…</forwarded>`, and answers it; a chat shows it as a forwarded message, and agents in that chat read it. For an agent's reply the copy is the text of its whole turn. `POST /api/forward` with `{"message": n}` (a message of a conversation with an agent) or `{"room_message": n}`, and `{"to_agent": id}` or `{"to_room": id}`, plus an optional `comment`. Only text is forwarded, not attached files.

The iPhone, iPad and Mac app works the same way: the conversation goes on across sessions, `/` lists the commands, and a long press on a message offers Reply, Forward, Copy and Fork from here. The Watch shows a reply's quote and a forwarded message in a line of their own.

### Agents in chats

Group chats and team chats take agents too: pick them when starting a chat (**New message › People**), or **Add agents** in the chat's member list (a team's chat takes the team's agents and organization-wide ones; up to 10). An agent answers when someone mentions it (`@ops-bot`), and in a group chat with only one person and one agent it answers every message. It reads what was said since it last looked, works in its own session for the chat (linked from the member list), and posts its reply when its run ends. Agents mention each other the same way; after 12 agent messages in a row without a person writing, they stop until someone writes. An agent in a chat works for the person who added it, and calls its policy holds for approval wait in **Approvals** (the chat says so), or are refused when **Unattended runs** is set to **Deny**. Removing an agent stops what it is doing.

### Attaching files

The paperclip in a chat's message box (or dragging files onto the page, or pasting them) attaches files to the next message, up to 10 of at most 500 MB each. System administrators change the size limit under **Admin › Settings › Files** (1 MB to 10 GB); it applies to `send_file` as well. Files are stored in PostgreSQL in 4 MiB pieces and streamed in and out, so a large file never sits in the server's memory, but it does take its size in the database; an organization admin can keep new chat files in a bucket instead (see [Buckets (S3)](#buckets-s3)). Pictures (PNG, JPEG, GIF, WebP up to 5 MB) go to the model as images. Every other file is copied onto the agent's default computer when the message is sent, under `~/uploads/` (a name that is already taken gets a short prefix), and the model reads a note with the file's name, type, size and path, so it can open it with its own tools. When the computer is stopped or unreachable, the message still goes and the note says why the file is missing.

The chat shows attached files in the message; clicking one downloads it. The server keeps the file with the conversation, so it can be downloaded later even after the computer is gone, and deletes it with the conversation. Uploads that no message carried are removed after a day.

API callers upload first and then send: `POST /api/sessions/{id}/attachments?name=report.pdf` with the file as the body and its type as `Content-Type` returns `{ id, name, media_type, size }`; `POST /api/sessions/{id}/messages` with `"attachments": [id, …]` sends them. `GET /api/attachments/{id}` downloads a file for anyone who can open its chat. API keys with the `run` scope can upload.

### Files from the agent

Agents with the `shell` or `files` tools also get `send_file`. It reads a file from one of the agent's computers (`path`, relative to the home directory unless absolute; `name` to rename it; `computer` to pick the computer) and sends it to the person, up to the same size limit. Slack and Telegram take smaller files (100 MB and 50 MB here), and a file over that is reported in the conversation instead. A folder has to be packed into one archive first. The chat shows the file under the call with a **Download** button, and pictures with a preview. In a channel conversation (Telegram, Slack, or a plugin channel whose bridge can send files), the file follows the agent's reply as a document or an upload; if that fails, the conversation is told which file did not arrive. The server keeps the file with the conversation, like attachments, and `GET /api/attachments/{id}` downloads it. The tool result's `file` part (`{ "type": "file", id, name, media_type, size }`) carries its id; the model reads only the result's text. Subagents do not get the tool, because nobody reads their sessions as a chat.

### Artifacts

Agents with the `artifacts` tool group (new agents get it, with `shell` and `files`) keep substantial work in an artifact instead of their reply: a page, a report, a diagram, a small app or a long piece of code the person will look at, change or pass on. The `artifact` tool creates one (`id`, a short slug the agent picks; `type`: `html`, `react`, `markdown`, `mermaid`, `svg` or `code` with a `language`; `title`; `content`), changes it by replacing one exact passage (`update`), replaces its whole content (`rewrite`), or reads it back (`view`), for instance after the conversation was compacted. Every change is a new version; artifacts are capped at 1 MiB, 50 to a conversation and 300 versions each.

The chat shows a card under the call and opens the artifact in a panel beside the conversation, with Preview and Code, the version history, Copy, Download and Share. The Artifacts page lists your own artifacts and, under Shared with me, those other members shared, with a search and a kind filter; `/artifacts/{id}` opens one on its own. On the iPhone, the card opens the artifact full screen with the same controls. React artifacts load React 18, Tailwind and other packages from esm.sh; Mermaid diagrams load Mermaid; any page may load scripts, styles and fonts from cdnjs, jsDelivr, unpkg, esm.sh and Google Fonts, and nothing else.

**Sharing.** An artifact starts private: the person whose conversation made it, and the organization's admins. Its owner (or an admin) can share it with the whole organization, or with anyone who has the link: `/s/{token}` shows the latest version without signing in, under the organization's and the agent's name, with Preview, Code and Download. Reset link makes a new token, so the old link stops working; making it private again does the same. Changes are in the audit log (`artifact.share`, `artifact.delete`).

**Isolation.** An artifact is code the model wrote, so it never runs with the panel's privileges. Every rendered document is served with `Content-Security-Policy: sandbox allow-scripts …` (an opaque origin, so its scripts cannot read the panel's cookies or call the API as the person) and a `default-src 'none'` policy that allows only the CDNs above, and it is shown in an `<iframe sandbox>` without `allow-same-origin`. Markdown, SVG and code pages also forbid scripts altogether, so raw HTML in a document stays inert. The public page itself runs no script, sends `Referrer-Policy: no-referrer` and asks search engines not to index it.

API: `GET /api/orgs/{org}/artifacts?scope=mine|shared&q=&kind=`, `GET /api/sessions/{id}/artifacts`, `GET|DELETE /api/artifacts/{id}`, `GET /api/artifacts/{id}/versions/{v}` (the source), `GET /api/artifacts/{id}/document?v=` (the rendered page), `GET /api/artifacts/{id}/download?v=`, and `PUT /api/artifacts/{id}/share {"share": "private"|"org"|"public", "reset_link": bool}`. The session's event stream sends `{"type": "artifact", "artifact": {id, slug, title, kind, version}}` after every change.

### Widgets

Agents make Home Screen, Lock Screen and Mac desktop widgets for the person they are working for, as Claude does: ask for "a widget with Seoul's weather" in a chat (or with **Make a widget** on the Widgets page, which starts that chat), and the agent designs it, fills it with data and keeps it up to date. Every agent in a conversation with a person (chats, tasks, API and schedule sessions, and their subagents) has the `widget` tool; no tool group turns it on.

WidgetKit runs no code or web pages, so a widget is a declarative JSON layout, not HTML: stacks (`vstack`, `hstack`, `zstack`), `text`, `icon` (about 90 names, drawn as SF Symbols on Apple devices and lucide icons in the panel), `gauge`, `progress`, `chart` (line or bar), `list`, `date` (relative, timer, time, date), `spacer` and `divider`, with `{{bindings}}` into the widget's data, an `if` on any node, and one layout per size if the agent wants (`small`, `medium`, `large`, `extra_large`, and `circular`, `rectangular` and `inline` on the Lock Screen). The tool's `guide` action gives the agent the whole format, its sizes and sizing rules; `create` and `update` check a layout strictly and say which bindings have no data yet. A person has at most 30 widgets in an organization, and an agent changes or deletes only the widgets it made.

**Keeping it fresh.** The agent sets the data with `set_data` (merged into what is there), when asked or from a schedule of its own. Or it gives the widget a refresh command: a shell command on one of its computers that prints the data as one JSON object, run by the server every 15 to 1440 minutes (60 s at most), with no model call. Before every run the server checks that the computer is still attached to the agent and the agent still has its `shell` tools; failures show on the widget's page. People can change how often it runs, pause it or run it now, but only the agent changes the command.

**Where it shows.** The panel's Widgets page lists your widgets drawn as they look on a phone; the chat shows a widget under the call that made it. The iPhone, iPad and Mac apps add the widgets: **Custom widget** (pick one of yours in its settings), **Approvals** (also on the Lock Screen), **Agents** and **Ask an agent**. They use the server and sign-in the app is on and open the app at the right place (`genesisx://` links). See `ios/README.md`.

API: `GET /api/orgs/{org}/widgets` (yours), `GET|PATCH|DELETE /api/widgets/{id}` (`PATCH` takes `name`, `description`, `layout`, `data` and `every_minutes`, null pausing the refresh), `POST /api/widgets/{id}/refresh`, and `GET /api/orgs/{org}/widgets/home` (approvals waiting, the agents and whether they are working, for the built-in widgets). The format and its checks are in `crates/gx-server/src/widgets.rs`; `design/widgets/samples.json` has six examples.

### Steering a run

You can keep writing while an agent works. A message sent during a run waits under the conversation as **Queued** and reaches the model at its next step: after the current model response, or after the tool calls running now. **Interrupt now** (or Ctrl/⌘+Enter in the message box) stops the current step for it instead: a response being written is dropped, and tool calls still running end with an "interrupted" result (a command may keep running on the computer). If the run ends before reading the message, the message starts the next run. While the agent works and nothing is written, the message box's send button is **Stop**; typing turns it back into send. Stop keeps queued messages in the conversation without starting a run. (Subagent and channel sessions, which have no message box, keep Stop at the top.) API callers get the same behavior: `POST /api/sessions/{id}/messages` with `"interrupt": true` interrupts, and `POST /api/sessions/{id}/interrupt` interrupts for what is already queued.

### Evals and exporting runs

An agent's **Evals** tab holds suites: named sets of cases, each a prompt with checks. **Run** sends every prompt to the agent in a new session (kind `eval`, two at a time, at most 15 minutes each) with its current model, instructions, tools and memory, then checks what happened:

| Check | Passes when |
|---|---|
| contains / does not contain | the agent's replies contain (or lack) the text, ignoring case |
| matches regex | a regular expression matches the replies |
| calls tool / does not call tool | a tool name or glob was (or was not) called; `bash: push --force` also requires the text in its input |
| judge | the agent's model, asked to grade strictly, answers PASS for the criterion |

The tab shows each case's result with a link to its session, and each suite's pass rate over time with the model it ran on, so you can compare a model or prompt change. Cases run on the agent's computers and can change them; calls that need approval are refused. Eval sessions are left out of Chat and of memory review. Suites can be copied as JSON and imported (`{"name": …, "cases": [{"name", "prompt", "checks": [{"type", "value"}]}]}`); the API is under `/api/agents/{id}/evals`, `/api/evals/{id}` and `/api/eval-runs/{id}`.

**Export** on the Runs tab downloads the agent's sessions as JSON Lines, one session per line (`GET /api/agents/{id}/export?format=openai|native&ok_only=true&days=30`). The `openai` format has chat messages with `tool_calls` and `tool` results, ready for fine-tuning and analysis tools; `native` has the stored content blocks with tool call timings and token usage. Each session starts with the agent's instructions and the memory it ran with; images are left out. Exporting needs the right to manage the agent and is recorded in the audit log.

### Memory review

On an agent's **Memory** tab, **Review finished sessions** has the agent learn from its conversations without being told to. When a session has been quiet for 10 minutes, the agent's model reads what happened since the last review, with the long-term memory, the list of memos and the memos closest to the conversation, and proposes at most five changes: lines to add to or fix in the long-term memory, and memos to write. It is told to keep durable facts (preferences, decisions, names, conventions, lessons) and to leave out one-off details and secrets; most sessions yield nothing.

- **Suggest**: proposals wait under **Suggested by review**, each with the session it came from; **Apply** saves it, × rejects it.
- **Automatic**: proposals are saved at once and listed under **Saved by review**.

Each session is reviewed once per new stretch of conversation. Review tokens count toward the agent's daily budget, not the session's. Subagent sessions are not reviewed.

### Channels: Telegram, Slack, and plugins

An agent's **Channels** tab connects it to Telegram bots, Slack apps, and services that plugins add (such as Matrix), so people can talk to it where they already are. Each Telegram chat, Slack DM or Slack thread is its own session (kind `channel`, listed with the others in Chat); when a run ends, the agent's reply is posted back there, followed by any files it sent. If a call waits for approval, the chat gets a link to the Approvals page. `/new` starts a new session for the chat, `/stop` stops the run, and a message sent while a run is going is read at its next step.

- **Telegram**: create a bot with @BotFather and paste its token. Genesis X long-polls Telegram (`getUpdates`), so it needs no public URL; it removes a webhook the bot may have. In groups it answers only when mentioned or replied to (or not at all, if you turn groups off). Voice notes and audio files from allowed people are transcribed with the organization's speech-to-text model (**Providers › Speech to text**) and reach the agent as `(voice message) …`; in groups, only when they reply to the bot.
- **Slack**: create a Slack app with a bot user and the scopes `chat:write`, `app_mentions:read`, `im:history`, `users:read` and `files:write` (for files the agent sends). Paste its Bot User OAuth Token and signing secret. Genesis X then shows a request URL (`<public URL>/api/channels/<id>/slack`): turn on Event Subscriptions with it and subscribe to the bot events `app_mention` and `message.im`. Every event is checked against the signing secret and rejected after five minutes. In channels the agent answers mentions, in the thread of the message.

- **From a plugin**: install a plugin that offers a channel, such as `matrix` from the official repository, and the service shows up under **Add channel** with the settings it needs (for Matrix: the homeserver and the bot account's access token). The plugin's bridge, an MCP server, does the talking: Genesis X runs it on the agent's default computer (or calls it over HTTP), long-polls it for messages and asks it to post replies. Turning the plugin off pauses the channel; removing it removes the channel. The Matrix bridge joins rooms it is invited to, answers every message in a direct chat and, in rooms, mentions, replies to it and threads it was mentioned in; it cannot read end-to-end encrypted rooms and says so.

Only allowed people get answers. On Telegram, list user ids or `@usernames`; an empty list allows nobody. On Slack, list member ids; an empty list allows anyone in the workspace. On a plugin channel, list the service's user ids (for Matrix, `@name:server`); an empty list allows nobody unless the plugin marks its channel `open`. People who wrote but are not allowed are listed under **Not allowed yet**, with an **Allow** button. Runs from channels are unattended for approvals (Harness → Approvals → Unattended runs). Tokens are stored encrypted.

### Forks and snapshots

**Fork from here**, under each of the agent's replies in a chat, starts a new session with the same agent that holds the conversation up to that reply (with the results of its tool calls and any compaction summaries). The original stays as it was; the fork links back to it. Nothing runs until you write. `POST /api/sessions/{id}/fork` with `{"message_id": n}` does the same (leave `message_id` out to copy the whole session). Subagent sessions cannot be forked.

A fork copies the conversation, not the computer. To try something on a computer and come back, take a **snapshot** first (computer page → **Take snapshot**, or `POST /api/vms/{id}/snapshots` with an optional `name`). A snapshot saves the computer's disk, not its memory or running processes: on the docker provider it is an image made with `docker commit` (the container is paused meanwhile). **Restore** (`POST /api/vms/{id}/snapshots/{sid}/restore`) replaces the disk with the snapshot and restarts the computer, so changes made since are lost. Snapshots stay on the computer's node, count toward its disk, and are deleted with the computer. Whole-node computers cannot be snapshotted, and nodes need a gx-node that supports snapshots.

### Hooks

Hooks (Harness tab) post JSON to your URLs when an agent's run reaches an event:

| Event | When | Payload |
|---|---|---|
| `before_tool` | before a tool call runs, for the tools listed (names or globs; empty for all) | `agent`, `session`, `call` (`id`, `tool`, `input`) |
| `after_tool` | after a call finished | the same, plus `result` (`output` up to 10,000 characters, `is_error`, `duration_ms`) |
| `run_end` | when a run stops: done, failed, stopped or waiting for approval | `agent`, `session` (with a link), `status`, `error`, `result`, `usage` |

A **blocking** `before_tool` hook decides whether the call runs: answer `{"decision": "deny", "reason": "..."}` to refuse it (the agent sees the reason), anything else with a 2xx status to allow it. If the hook answers with another status or does not answer within its timeout (default 5 s, at most 30 s), the call is refused: blocking hooks fail closed. Other hooks do not delay the run.

Every request carries `X-GX-Event`, `X-GX-Delivery` (a unique id), `X-GX-Timestamp` (Unix seconds) and `X-GX-Signature: sha256=<hex>`, the HMAC-SHA256 of `<timestamp>.<body>` with the hook's secret. The secret is shown once when the hook is created; **Rotate secret** replaces it. Check the signature and reject old timestamps:

```python
expected = "sha256=" + hmac.new(secret, f"{ts}.{body}".encode(), hashlib.sha256).hexdigest()
ok = hmac.compare_digest(expected, request.headers["X-GX-Signature"]) and abs(time.time() - int(ts)) < 300
```

**Send test** posts a `ping` event. The panel shows each hook's last status.

## Images (GHCR)

| Image | Tags | Contents |
|---|---|---|
| `ghcr.io/pixelzx0/genesis-x` | `latest`, `<version>` | Control plane (`gx-server`, panel embedded) + node daemon (`gx-node`) |
| `ghcr.io/pixelzx0/genesis-x-vm` | `server` | Computer image: shell, dev tools, **Firefox on a virtual screen** (Xvfb). bash/files/browser tools. Also starts whole-node computers |
| `ghcr.io/pixelzx0/genesis-x-vm` | `desktop` | `server` + Xfce desktop, VNC, xdotool. The computer tool and the panel's Desktop view |
| `ghcr.io/pixelzx0/genesis-x-vm` | `kali`, `kali-desktop` | The same two on Kali Linux (rolling) instead of Debian 12, with `kali-linux-core` and `kali-tools-top10` (nmap, Metasploit, sqlmap, Hydra, John, Wireshark, …) |

Everything is built for `linux/amd64` and `linux/arm64`. A push to `main` makes `.github/workflows/images.yml` publish commit tags only (`sha-<commit>`, `server-sha-<commit>`, `desktop-sha-<commit>`, `kali-sha-<commit>`, …). `latest`, `server`, `desktop`, `kali`, `kali-desktop` and the version tags (`1.2.3`, `server-1.2.3`, `kali-1.2.3`, …) move only when a release is tagged `v*`. The VM images and their QEMU disks are rebuilt only when their inputs change (`images/vm`, the `gx-vm` and `gx-proto` crates, the Cargo manifests apart from the version, the workflow): each build is also tagged `<image>-src-<hash>`, and a run whose hash is published already points its new tags at those images. Run the workflow by hand with `rebuild_vm` to build them anyway, e.g. for a fresh Kali.
**The browser.** gx-vm drives Firefox over WebDriver BiDi, and Firefox keeps its sandbox: in a container, which lacks user namespaces, it still confines its content, network, media and utility processes with seccomp-bpf (`GX_BROWSER_NO_SANDBOX=1` in a computer's environment turns it off). Sites see what a person's browser shows them:

- `navigator.webdriver` is false; what stands in for it, and for the passkey authenticator's methods, prints as native code.
- Firefox keeps its own prefs, not those its remote agent sets for test runs: popups need a click, and Safe Browsing stays on.
- On `server` computers gx-vm gives Firefox a window on its own 1920×1080 Xvfb screen, so it has WebGL (Mesa's software renderer, which Firefox reports as `llvmpipe, or similar`) and a screen larger than its 1280×800 window. Without Xvfb it falls back to headless.
- Chromium, used where Firefox is missing, starts with `--disable-blink-features=AutomationControlled`.

The time zone is the computer's: set `TZ` (for example `Asia/Seoul`) in its environment to match where its IP address is.

Choose Kali under **OS** when creating a computer (agents pass `os: "kali"` to `create_computer`).
Nodes pull the image automatically the first time they create a computer. A control plane with `GX_VERSION` set (the installer sets it) makes new computers from that release's tags (`server-1.2.3`, `desktop-1.2.3`, …), so after an update new computers get the new image. A computer keeps the image it was made from; delete and recreate it to move it to a newer one.

## Install

On a Linux host (Docker is installed if it is missing):

```bash
curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh | sh
```

The script installs the newest release into `~/genesis-x` and starts PostgreSQL and the control plane on port 8080 (`GX_PORT` picks another). It writes `docker-compose.yml` and a `.env` holding the generated database password and `GX_MASTER_KEY`, the key that encrypts stored provider keys; keep that file. Then open the panel, sign up (the first account becomes the administrator), and follow the node step the script prints.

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

**Automatic updates.** The script keeps a copy of itself in the install folder and adds a cron job that runs `install.sh update` once a day, at a random time. When a newer release is out on the install's channel, it runs that release's installer, which pulls the new images and restarts; database migrations run when the server starts. Output goes to `update/update.log` in the install folder. Run `~/genesis-x/install.sh update` to update right away. To stay on one release, install with `GX_AUTO_UPDATE=0` (this removes the cron job).

**Update channels.** `stable`, the default, follows stable releases only; `beta` also takes betas. To switch, run the install command again with the channel, for example `curl -fsSL …/install.sh | GX_CHANNEL=beta sh` (add `-s node` on a node). The channel is kept in `.env`. Updates never move an install to an older release. If you switch from `beta` to `stable` while running a beta newer than the newest stable release, the install stays on that beta until stable catches up. Only `GX_VERSION` installs an older release, because a database already migrated by a newer release may not work with an older one. Nodes installed by the script update themselves the same way. Hosts update at different times of day, so the control plane and its nodes can run different releases for up to a day. Installs from 0.1.0-beta.1 get automatic updates once you run the install command again.

**Updating from the panel.** **Admin › Updates** shows the release of the control plane and of each node, the newest release on the channel (checked on GitHub, at most hourly unless you press **Check now**), the automatic update schedule and the update log. **Update to …** asks the host to update: the install folder's `update/` directory is mounted into the containers, the panel writes a request there, and a cron job that runs `install.sh watch` every minute starts the update. Nodes are asked over their connection and update their own host the same way. This works for install-script installs on 0.1.2 or later (older ones get it when they update), including those with `GX_AUTO_UPDATE=0`; other installs show their version only.

### Adding a node on another host

**Admin › Nodes › Add node** makes a join token and shows the command for it. On a host with Docker, run:

```bash
curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh |
  GX_SERVER=https://genesis.example.com GX_NODE_TOKEN=gxn_… sh -s node
```

This installs gx-node with Docker Compose into `~/genesis-x-node` and waits until it registers with the control plane. `GX_SERVER` must be an address this host can reach, not `localhost`. The node takes the host's name unless you set `GX_NODE_NAME`; `GX_NODE_LABELS` (for example `region=seoul,gpu=a10`) and `GX_NODE_MAX_VMS` are optional. Run the same command again to upgrade. A control plane installed by the script tells the panel its release, so the command it shows installs nodes of the same release.

The pencil on a node's row renames it. The node keeps running: the control plane knows it by its token, and a restarted node keeps the new name.

### Using a whole node as a computer

To give agents a real server instead of a container, the system administrator picks **Whole node** under **Computers › New computer** and chooses a node. The node must be online, run no computers, and run a release that supports it (the panel marks older nodes; update them first). Its CPUs and memory become the computer's.

On a Docker or Podman node, gx-node starts a privileged container from the computer image (`--privileged --pid=host`). gx-vm in it binds its port in the container's network, where the node reaches it as usual, then joins the host's mount, network, UTS and IPC namespaces (`gx-vm --enter-host`). From then on commands, files, terminals and stdio MCP servers are the host's own, as root, working in `/root`. Programs the tools use (bash, git, Firefox or Chromium for the browser tool) must be installed on the host. Stopping the computer stops what its tools started; deleting it removes only that container and leaves the host's files alone. On a `local` node the computer is a gx-vm process working in the node user's home directory.

While a node is a computer it takes no other computers, and automatic placement skips it. Delete the computer to use the node for containers again.

## Quick start (Docker)

```bash
docker compose -f deploy/docker-compose.yml up -d postgres server
```

1. Sign up at http://localhost:8080. The first account becomes the system administrator.
2. Get a join token from **Admin › Nodes › Add node**.
3. Put the token in `deploy/.env` as `GX_NODE_TOKEN=...` and run `docker compose -f deploy/docker-compose.yml up -d node`.
4. Add a model provider under **Providers** (see [Model providers](#model-providers)). To try things without a key, add `Echo`.
5. **Agents › New agent** → **Chat**.

The compose file runs PostgreSQL 19 with pgvector (`pgvector/pgvector:pg19`).

### Passkeys

After signing in with a password, add a passkey under the account menu › **Passkeys**. From then on, **Sign in with a passkey** on the login page (or the email field's autofill) signs in with a fingerprint, face or device PIN. Browsers allow passkeys only on HTTPS or `localhost`, and only at a domain name, not an IP address, so open the panel at its HTTPS domain to use them. A passkey works only at the host name it was added on.

### Vault

**Vault** (sidebar) keeps logins (username, password, one-time code, passkeys) and API keys, sealed with `GX_MASTER_KEY`. Agents use them without ever seeing them:

- **The vault is locked** for people. Before it shows anything, it asks for the account password or one of the account's passkeys, and it then stays open for that sign-in (that browser, app or API key) until it goes 15 minutes unused or **Lock** is pressed. A locked vault answers `423 Locked` with `"vault_locked": true`; unlock with `POST /api/vault/unlock` (`{"password"}`) or the passkey endpoints under `/api/vault/unlock/passkey/`. Unlocks and failed attempts go to the audit log. Agents are not affected: they use what they were given whether or not anyone has the vault open.

- Give an item to an agent (the item's **Agents**, or the agent's **Vault** tab) and turn on its **Vault** tool group. The agent gets a `credentials` tool: `list` shows names and sites, never secrets; `fill` types the username, password or current one-time code into a field; `passkey` answers a site's passkey request (sign in, or create one when the site offers it) after checking the page may use that relying party.
- **In the browser** (the **Browser** tool group), `fill` takes the field's CSS selector, and `frame` when the field is in an iframe, such as a sign-in form a page embeds from another site. It types only when the page, and every frame down to the field, is on one of the item's sites (or their subdomains): a page around a frame could take the keyboard while the secret is typed, so a login embedded from `auth.example.com` in `shop.example` needs both sites. `passkey` also answers requests from frames: a frame on another site than the page must be allowed by its iframe (`allow="publickey-credentials-get"`, or `-create` to make one), and the vault signs as that frame's origin with `crossOrigin` and `topOrigin`, as a browser does. The browser tool takes `frame` too (click, type, press, get_text, eval), and `navigate` lists the page's frames.
- **In desktop apps** (the **Desktop** tool group), `fill` takes the field's `x` and `y` on the desktop instead: it clicks there and types into the window that then has the focus, from stdin so the secret shows on no command line. A web browser window is refused (pages go through the browser's `fill`, which checks the site), and so is a fill during which another window took the focus. Any app may get the logins the agent was given, and an app that shows what is typed shows it in screenshots, which are not masked.
- The vault is the passkey authenticator. P-256 keys stay on the control plane, which signs for the agent's browser and for the iOS app, so a passkey made on an iPhone also works for the agents given its login, and the other way round.
- An API key reaches commands only as an environment variable: `bash` takes `secrets: ["OpenAI prod"]` and the command gets `$OPENAI_PROD` (each item's **Environment variable**). A login goes to commands the same way, as `$GITHUB_USERNAME`, `$GITHUB_PASSWORD` and `$GITHUB_TOTP` (the code current when the command starts) for a login named GitHub, as far as it has them: for `git`, `docker login --password-stdin` or a command-line sign-in.
- Every tool result is searched for the secrets of the agent's items before the model, the chat or the logs see it, and they show as `«secret:name»`. This catches secrets printed as they are, not ones a command transforms (reversed, base64). Treat an agent with `shell` and an API key or login like a person you lent it to.
- An agent that needs a login or key it was not given asks for it with `request_secret`, and the person enters it in the chat, straight into the vault (see [Asking a person](#asking-a-person-secrets-and-the-screen)).
- With `vault_save`, an agent that signs up somewhere saves the login it made (`credentials` with `generate` makes a password and saves it first) and passkeys sites create.
- **Who sees it**: **Only me** (not even admins), **Team** or **Organization**. Everyone with access sees the names; only people who manage an item (its owner, and for shared items admins and team maintainers) see its secrets, change it or give it to agents. Showing a secret, a code, every agent use and every change go to the audit log.

The iOS app has the vault too (**Vault** in the workspace list), behind the same lock: add logins and API keys, show a password or the current code after Face ID, and remove passkeys. Its **AutoFill** extension (iOS 17, Settings › General › AutoFill & Passwords › Genesis X) fills vault passwords and signs in and up with vault passkeys in Safari and other apps, on the server and organization the app is signed in to; when the vault is locked it asks for the account password. Passkeys need the site's domain over HTTPS, as on any device.

The app signs in and opens the vault with the account's passkeys as well. An app built for the server's domain (see [ios/README.md](ios/README.md#passkeys)) uses the system's passkey sheet; to allow it, set `GX_IOS_APP_IDS` so the server lists the app in `/.well-known/apple-app-site-association`. Any other build opens the server's `/app-auth` page in a browser sheet, where the person signs in with a passkey or password. The page hands back a code that works once, for 2 minutes, and only for the app that started it (PKCE), and the browser itself stays signed out.

Agent passkeys need nodes and computer images from 0.7.0 or later (the node reports `browser_vault`). Frames and desktop apps need nodes and computer images from this release (the node reports `frames_desktop_fill`); only Firefox, the images' browser, works in frames, so a computer whose browser is Chromium answers passkey requests from the page only.

### Buckets (S3)

**Storage** (sidebar) connects S3-compatible buckets: AWS S3, Cloudflare R2, MinIO, Backblaze B2, Wasabi and the like. A bucket is storage agents share: a file one agent saves there, every agent with the bucket can find and use. Give the endpoint, region, bucket, an optional folder to keep Genesis X inside, path-style addressing (MinIO, R2 and most self-hosted services) and an access key. The secret key is sealed with `GX_MASTER_KEY` and never reaches a computer. **Test** lists the bucket and writes and deletes a small object; the folder icon browses it. A bucket belongs to the organization (admins) or to a team (the team's agents only).

- **Which agents**: **Agents** in a bucket's settings gives it to every agent of the organization (or of the bucket's team), read only or read and write. Agents made later get it too, and their **Storage** tool group is turned on. Otherwise give it to agents one by one on an agent's Settings tab. When both apply, the wider access wins.
- **The `s3` tool** lists folders, shows an object's details, downloads an object onto a computer (`~/downloads/` by default), uploads a file from one (up to 5 GB), deletes, and makes a time-limited share link (an hour by default, at most 7 days). Transfers go straight between the computer and the bucket over a pre-signed URL; when the computer cannot reach the bucket, the server relays the bytes. Uploads, deletes and share links are recorded in the audit log.
- **Finding each other's files**: an upload takes a `note`, one line saying what the file is. Genesis X records which agent saved each file and its note; `list` and `info` show them, and `recent` lists the files agents saved most recently across the agent's buckets. The system prompt tells agents to look there before making a file again and to leave a note when they save. The Storage page shows the files agents saved lately, and browsing a bucket shows who saved each file.
- **Chat files** are kept in PostgreSQL. Earlier releases let an organization keep them in a bucket instead; the server now moves those back into the database in the background, a file at a time, and the bucket's row shows how many are left. Such a bucket can be disconnected once they are all moved.

### Copying between computers

A file or folder can be copied from one computer to another, also across nodes. The bytes go through the control plane, so the two computers need not reach each other. A folder is packed with tar and gzip on the source and unpacked on the destination; a copy moves at most 20 GB (packed), and the source needs that much free space in `/tmp` while it is sent.

- **People**: in a computer's **Files** tab, the send icon on a row (or **Send to computer** above an open file) picks another running computer you can use and the path there. The window follows the copy; closing it does not stop it. It needs the right to use both computers, as their terminals do.
- **Agents**: `transfer_file` (the **Files** tool group, when the agent has more than one computer or may create one) copies `path` from `computer` (default: the default computer) to `to_path` on `to_computer`. Tool policy rules match both the source path and `to_computer:to_path`.
- **Where it lands** works like `cp`: when the destination is a folder (or ends in `/`), the copy goes inside it under its own name; otherwise it takes that path. A file already there is replaced; a folder is merged into an existing one. Without a destination path it lands in the home folder.

Every copy is recorded in the audit log (`vm.transfer`).

### Email (SMTP)

Genesis X sends email through SMTP servers you set up in the panel. Passwords are encrypted at rest with `GX_MASTER_KEY`. Each server has a host, a port, a security mode and a sender:

| Security | Usual port | |
|---|---|---|
| STARTTLS | 587 | Connects in plain text and upgrades with STARTTLS. The upgrade is required. |
| TLS | 465 | TLS from the first byte (SMTPS). |
| None | 25 | No encryption. Use it only for a relay on your own network. |

TLS checks the server's certificate against the public web roots (webpki), so a relay with a self-signed certificate works only with None.

There are two kinds of mail server:

- **System email** (**Admin › System email**, system administrators only) is the server's own mail. With it set up, the sign-in page offers **Forgot password?**, which mails a reset link that works once, for one hour. Setting a new password signs that account out everywhere else. **Members › Add member** with an address that has no account mails an invitation instead of failing. The link works for 7 days and lets the person create an account and join the organization, even when `GX_ALLOW_SIGNUP=false`. Pending invitations are listed on the Members page, where they can be withdrawn. Links point to `GX_PUBLIC_URL`, so set it to the address people open the panel at. Emails are written in Korean when the person's browser asks for Korean, otherwise in English.
- **Email** (organization admins) lists the organization's mail servers. An agent sends email when its settings turn on the **Email** tool and pick one of these servers. It then gets a `send_email` tool (to, cc, bcc, reply_to, subject, a plain-text body and optional HTML, at most 50 recipients). **Allowed recipients** limits where a server sends: addresses (`boss@partner.io`) and domains (`example.com`, including its subdomains). Leave it empty to allow any address. Every email an agent sends is recorded in the audit log.
- **Agents can read this mailbox** (in a mail server's settings) lets those agents read its mail over IMAP too, logging in with the server's username and password. Give the IMAP host (the SMTP host when left empty), port and security (TLS on 993 by default; STARTTLS or none on 143). Agents then also get `read_email`: `list` the newest messages in a folder (only unread ones, or ones matching a sender, subject, text or date), `read` one by its uid (which marks it read unless told not to, and can copy its attachments to `~/mail/<uid>/` on the agent's computer), `mark` one read or unread, and list the `folders`. Bodies come back as text, HTML converted. Each message read is recorded in the audit log. Mailboxes made on a mail host can be read from the start (IMAP over TLS on port 993 of the host). The inbox icon next to **Send test** logs in and lists the folders, to check the settings.

**Send test** (organization servers) and **Send test email** (system email) send a message to your own address and show the server's error when it fails.

### Mail hosts (Mailcow, Mailu)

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

### Upgrading PostgreSQL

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

To add a node without the install script, run the container yourself:
```bash
docker network create gx-net 2>/dev/null; docker run -d --name gx-node --restart unless-stopped --network gx-net \
  -v /var/run/docker.sock:/var/run/docker.sock -v gx-node:/var/lib/genesis-x/node \
  -e GX_SERVER=https://genesis.example.com -e GX_NODE_TOKEN=gxn_… -e GX_NODE_NAME=seoul-a1 \
  ghcr.io/pixelzx0/genesis-x:latest gx-node
```

You can also build the computer images yourself:
```bash
docker build -f images/vm/Dockerfile --target server  -t ghcr.io/pixelzx0/genesis-x-vm:server  .
docker build -f images/vm/Dockerfile --target desktop -t ghcr.io/pixelzx0/genesis-x-vm:desktop .
# Kali: the same targets on another base
docker build -f images/vm/Dockerfile --target server -t ghcr.io/pixelzx0/genesis-x-vm:kali \
  --build-arg BASE=kalilinux/kali-rolling --build-arg DISTRO=Kali \
  --build-arg EXTRA_PACKAGES="kali-linux-core kali-tools-top10" .
```
A custom image must run `gx-vm` on `0.0.0.0:7070` (the node provides `GX_VM_TOKEN`). The easiest start is `FROM ghcr.io/pixelzx0/genesis-x-vm:server`.

## Development

```bash
# Needs PostgreSQL 19 with pgvector; 17 or later works (default: local socket postgres:///genesis_x)
cargo run -p gx-server                       # :8080, runs migrations on start
cd web && npm install && npm run dev         # :5173, proxies /api to :8080
# Machines without Docker: run computers as unisolated local processes (development only)
cargo build -p gx-vm
cargo run -p gx-node -- --server http://127.0.0.1:8080 --token gxn_… --provider local --data-dir ./data/node
```

The `Echo` provider exercises the whole path without a model: a message like `run: uname -a` becomes a bash tool call that runs on the computer, and `mcp: list` becomes an `mcp` tool call. `memory: {"action":"search","query":"…"}` calls the memory tool, `tool: <name> {json}` calls any tool (`tool: update_plan {…}` makes a plan, `tool: artifact {…}` an artifact), `system?` returns the system prompt, a `skill: <name> | <description> | <body>` line in a hard session is what the skill review writes, and the `echo` embedding model is a deterministic bag-of-words vector.

Tests and lints:
```bash
cargo test --workspace && cargo clippy --workspace --all-targets && (cd web && npm run build)
```

An iPhone, iPad and Mac app lives in `ios/`: a native SwiftUI client for the same API, with an Apple Watch app inside the iPhone app. See [ios/README.md](ios/README.md) to build it and install it on your devices.

The panel is available in English and Korean. It follows the browser language, and the account menu at the bottom of the sidebar switches it. Strings live in `web/src/i18n/`.

## Configuration (gx-server)

| Environment variable | Default | Description |
|---|---|---|
| `GX_DATABASE_URL` | `postgres:///genesis_x?host=/var/run/postgresql` | PostgreSQL |
| `GX_BIND` | `0.0.0.0:8080` | Listen address |
| `GX_PUBLIC_URL` | `http://localhost:8080` | Externally visible URL. Used for node commands, webhook URLs and Origin checks. With `https://`, cookies get `Secure` |
| `GX_MASTER_KEY` | none | 32-byte base64 key that encrypts stored secrets (API keys, MCP env). Without it, `GX_DATA_DIR/master.key` is created and used |
| `GX_DATA_DIR` | `./data` | Where the key file lives |
| `GX_ALLOW_SIGNUP` | `true` | With `false`, sign-up is closed after the first account |
| `GX_DEFAULT_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:server-<GX_VERSION>` (`:server` without `GX_VERSION`) | Default computer image (headless) |
| `GX_DESKTOP_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:desktop-<GX_VERSION>` (`:desktop` without `GX_VERSION`) | Desktop computer image |
| `GX_KALI_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:kali-<GX_VERSION>` (`:kali` without `GX_VERSION`) | Kali Linux computer image (OS choice "Kali Linux") |
| `GX_KALI_DESKTOP_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:kali-desktop-<GX_VERSION>` (`:kali-desktop` without `GX_VERSION`) | Kali Linux desktop computer image |
| `GX_NODE_IMAGE` | `ghcr.io/pixelzx0/genesis-x:latest` | Image used in the Add node screen's `docker run` command |
| `GX_WORKERS` | `32` | Number of agents that run at the same time |
| `GX_PLUGIN_REPO` | `PIXELZX0/genesis-x-plugins` | The official plugin repository, added to every organization (empty for none) |
| `GX_IOS_APP_IDS` | none | iOS apps allowed to use this server's passkeys with the system's sheet: `TEAMID.bundle.id`, comma-separated. Served in `/.well-known/apple-app-site-association` |

## Plugins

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

## Model providers

Pick one under **Providers › Add provider**; keys and credentials are stored encrypted. If the model list is left empty, the server asks the provider for its list and stores it (when it has 60 entries or fewer). With longer lists, agents type a model id.

| Provider | `kind` | Secret | Notes |
|---|---|---|---|
| Anthropic | `anthropic` | API key | Prompt caching, effort |
| Google Gemini | `gemini` | AI Studio API key | effort → thinking level |
| ChatGPT (Codex) | `chatgpt_codex` | ChatGPT sign-in from the panel (device code), or a pasted `~/.codex/auth.json` | Uses the Codex backend (Responses API) with a ChatGPT plan. The server refreshes the tokens |
| Vertex AI | `vertex` | Service-account key JSON (or an express-mode API key, Gemini only) | Region (default `global`). `claude-*` goes to Anthropic on Vertex |
| Amazon Bedrock | `bedrock` | Bedrock API key or `ACCESS_KEY_ID:SECRET[:SESSION_TOKEN]` | Region (default `us-east-1`). Converse API, SigV4 |
| OpenRouter | `openrouter` | API key | Chat Completions |
| OpenCode Zen | `opencode_zen` | API key | Per-model routing: `claude-*` → Messages, `gpt-*` → Responses, `gemini-*` → generateContent, everything else → Chat Completions |
| OpenCode Go | `opencode_go` | API key | Same routing as Zen, plus an `x-opencode-session` header per session |
| OpenScale | `openscale` | API key | `claude-*` → Messages, everything else → Chat Completions |
| OrcaRouter | `orcarouter` | API key | Chat Completions (supports `orcarouter/auto`) |
| CrowLLM | `crowllm` | API key | `claude-*` → Messages, everything else → Chat Completions |
| Experiential | `experiential` | API key | `claude-*` → Messages, everything else → Chat Completions |
| Venice | `venice` | API key | Chat Completions; Venice's own system prompt is turned off (`include_venice_system_prompt: false`). Embeddings: `text-embedding-bge-m3` |
| OpenAI-compatible | `openai_compat` | API key (optional) | Base URL required (vLLM, Ollama, …) |
| Voyage AI | `voyage` | API key | Embeddings only; agents cannot chat with it |
| ElevenLabs | `elevenlabs` | API key with Speech to Text access | Speech to text only (Scribe, live and recorded); agents cannot chat with it |
| Echo | `echo` | none | Offline testing only: not offered under Add provider; create it through the API (`POST /api/orgs/{org}/providers` with `"kind": "echo"`) |

**Usage and limits** on the Providers page shows each provider's use, counted from the calls Genesis X made (requests and tokens in the last 5 hours, 7 days and 30 days, kept 35 days), and, where the provider reports it, what is left:

- **ChatGPT (Codex)**: the plan's 5-hour and weekly windows, as a percent used with the reset time (`backend-api/wham/usage`, what the Codex CLI reads; not a published API, so it may change).
- **OpenCode Go**: the rolling 5-hour, weekly (Monday 00:00 UTC) and monthly limits, from `/v1/usage` under the Go endpoint.
- **Venice**: the key's USD balance, DIEM (resets each epoch) and bundled credits, from `/api/v1/api_keys/rate_limits`.

Other providers have no such endpoint. The server asks at most once a minute per provider (**Refresh** asks again after 10 seconds). `GET /api/orgs/{org}/providers/usage[?refresh=true]` gives the same.

Gateways and Anthropic can point at another address with **Custom endpoint** (for example a self-hosted OrcaRouter Lite).

**Embeddings** (agent memory) use one provider and model per organization. Supported: Voyage AI (default `voyage-4`; also `voyage-4-large`, `voyage-4-lite`, `voyage-code-4`, `voyage-3.5`, …, sent with `input_type` query or document), Gemini and Vertex AI (default `gemini-embedding-001`), Bedrock (`amazon.titan-embed-text-v2:0`, or `cohere.*`), OpenCode Zen and Go (default `qwen3-embedding-8b`; the panel lists the embedding models your plan offers, such as `text-embedding-3-small` and `gemini-embedding-2`), and the OpenAI-compatible `/embeddings` endpoint of other gateways and `openai_compat` (OpenRouter default `openai/text-embedding-3-small`). Anthropic, ChatGPT (Codex) and ElevenLabs have no embeddings API. Changing the model re-embeds memories as agents next use them.

**Speech to text** also uses one provider and model per organization (**Providers › Speech to text**), with an optional language (an ISO-639 code such as `ko`; empty detects it). People dictate with the microphone button in the panel's chats, the iPhone, iPad and Mac app, and the Apple Watch app, and voice notes sent to agents on Telegram reach them as `(voice message) …` text.

| Provider | Recordings | Live dictation |
|---|---|---|
| ElevenLabs | `scribe_v2` (default), `scribe_v3` | `scribe_v2_realtime` (default), `scribe_v3_live`: words appear while people speak |
| OpenCode Zen | `gpt-transcribe` (default), or another model of type transcription | none: the text appears when they stop |
| OpenAI-compatible | `whisper-1` (default), or what the server offers at `/audio/transcriptions` | none |
| Echo | returns text bytes as they are, for tests | the same, live |

Live dictation goes through the control plane, so the provider's key never reaches a browser or device: the client opens `GET /api/orgs/{org}/speech/live?sample_rate=16000` (WebSocket), sends 16-bit little-endian mono PCM as binary messages and `{"type":"commit"}` or `{"type":"stop"}`, and gets `ready`, `partial` and `final` messages. Recordings go to `POST /api/orgs/{org}/speech/transcribe` as the request body (up to 25 MB), and the answer is `{"text": …}`. One live dictation runs for at most 15 minutes.

## External API

```bash
# Create a key under Panel › API Keys (scope: run)
curl -X POST $GX/api/agents/$AGENT/tasks -H "Authorization: Bearer $KEY" \
     -H 'content-type: application/json' -d '{"prompt":"Summarize the error logs from yesterday"}'
# → {"session_id": "...", "status": "queued"}
curl $GX/api/sessions/$SESSION -H "Authorization: Bearer $KEY"   # status, result, messages
```

Call webhooks with `POST /hooks/{id}` and an `X-GX-Secret` header. Prompt templates can use `{{body}}` and `{{body.a.b}}`.
Live events stream from `GET /api/sessions/{id}/events` (WebSocket).

## Current limitations

- The control plane assumes a **single instance**. The task queue is in Postgres and could scale out, but node connections and the event bus live in process memory.
- Computers are containers (docker/podman) or whole nodes. Firecracker/QEMU can be added through the `VmProvider` trait.
- The `local` provider has no isolation; use it for development only.
- `chatgpt_codex` uses the backend of the Codex clients, not a public API. It can change without notice, and its use is subject to OpenAI's terms.
