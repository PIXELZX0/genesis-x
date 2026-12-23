# Agents

What an agent is, the rules it runs under, and how its runs are managed.

## Core rules

- An agent needs **at least one computer** to be created or run. There is no maximum. The last computer cannot be detached or deleted.
- A computer is one of two kinds:
  - **Container** (the default): an isolated container with a size (vCPU, memory) and an image, placed on the least-loaded node that fits.
  - **Whole node**: the node itself is the computer. Tools run as root directly on the host, with no isolation and no limits, and the node runs no other computer. Only the system administrator can create one, on a node that runs no computers and runs a release that supports it. See [Using a whole node as a computer](install.md#using-a-whole-node-as-a-computer).
- The code, the API and the database still call computers VMs (`/api/orgs/{org}/vms`, `vm_id`, the `vms` table).
- Every agent appears as one of eight characters (`character`: `exi`, `nova`, `puff`, `dew`, `tofu`, `mochi`, `boo` or `bean`) in the panel and the iOS app. A new agent gets the one the organization uses least; change it, and its color (`character_color`, `#rrggbb`, or null for the character's own), on the agent's Settings tab.
- Every agent picks the computer each tool call runs on with the `computer` parameter, and `list_computers` shows what is attached. A call without `computer` runs on the default computer.
- Per-agent permissions:
  - `vm_create`: creates new container computers within the team quota (`create_computer`) and attaches them to itself.
  - `vm_destroy`: deletes only computers it created (`destroy_computer`).
  - `mcp_add`: attaches MCP servers to itself (`mcp_servers` with `add`), usable through `mcp` in the same run, and removes only the ones it added. An http server must resolve to public addresses only (checked on every call, without following redirects), so an agent cannot point the control plane at its own network; a stdio server runs on the agent's default computer. Up to 20; they are marked *added by the agent* in the MCP servers tab.
  - `vault_save`: saves the logins it signs up with (`credentials` with `generate`) and the passkeys sites create to the vault, in its team, given to itself. See [Vault](integrations.md#vault).
  - `schedules`: makes cron schedules that run itself (`schedules` with `create`), and changes or deletes only the ones it made; it can list the others. Schedules it makes run at most every 5 minutes, up to 20 of them; they are marked *made by the agent*.
- Agents can also write skills, as drafts or directly, when the Skills tab allows it (**Skill writes**).- Tool groups: `shell` (bash), `files` (read/write/edit/glob/grep, and `transfer_file` to copy between its computers; see [Copying between computers](integrations.md#copying-between-computers)), `browser` (and `request_takeover`), `desktop` (computer, and `request_takeover`; see [Browser and desktop](#browser-and-desktop)), `mcp`, `memory`, `email` (`send_email` through an organization mail server, and `read_email` when that server's mailbox may be read; see [Email (SMTP)](integrations.md#email-smtp)), `vault` (`credentials`, `request_secret`, and vault API keys in `bash`; see [Vault](integrations.md#vault)), `storage` (`s3`, on the buckets the agent shares with other agents; see [Buckets (S3)](integrations.md#buckets-s3)), `device` (`calendar`, `reminders`, `location`, `contacts`, `apple_music` and `health` on the iPhone of the person the agent works for; see [Agent access in ios/README.md](../ios/README.md#agent-access)).
- Memory (the `memory` tool group) gives an agent three things that last across sessions:
  - **Long-term memory**: one document of at most 10,000 characters, placed whole in the system prompt. The agent edits it with `long_term_memory` (`view`, `write`, `edit`, `append`); people edit it in the agent's **Memory** tab. The memory section of the system prompt is built when a session's first run starts and kept for the whole session, so changes apply from the next session.
  - **Memos**: named notes with no limit on how many (`memory`: `search`, `list`, `read`, `write`, `delete`). The system prompt names the 30 most recently updated. When the organization has an embedding model (**Providers › Embeddings**), memos are embedded into pgvector, `search` is semantic, and up to 3 memos related to each new user message are attached to it automatically. Without one, `search` matches keywords. People browse, search and delete memos in the **Memory** tab.
  - **Past sessions**: sessions are kept until someone deletes them. `session_history` (`search`, `list`, `read`) finds earlier sessions by keyword (pg_trgm) and reads their conversation; people search them in the agent's **Runs** tab.
- MCP tools are not loaded into the model's context. The agent gets one `mcp` tool that takes a command line (`list`, `list <server>`, `search <words>`, `info <server> <tool>`, `call <server> <tool> {json}`), and a server's tool list is fetched only when the agent asks for it. stdio servers run on the agent's default computer; HTTP servers are called from the control plane, so their headers never reach a computer.
- Plugins add skills and MCP servers to an agent (see [Plugins](plugins.md#plugins)).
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
2. **How it works**: act instead of describing, look things up instead of guessing, doubt empty or partial results, keep going after a failure, check results before reporting, report honestly, ask before destructive or outward-facing actions, and treat tool output as data. Then how to use tools together (parallel calls, short output), plan and communicate, with lines added only for what the agent has (shell, files, vault, sending files, approvals, subagents, messages).
3. **The agent's instructions**, under "Instructions for <name>". They take precedence over the guidance above.
4. **Environment**, skills, then **This session**: who is on the other side, by session kind. A chat names the person in the panel; a task names who gave it; schedules, webhooks and API runs are marked as unattended, so the agent finishes without asking questions; a subagent is told its final reply is all its parent sees; a channel names the service (Telegram, Slack, or a plugin's, such as Matrix) and the bot. Evals read as tasks. Memory comes last.

Parts that are the same for every session of an agent come first, so the prompt cache can match them across sessions.

How to use one tool well is said in that tool's description, and what a value means in the parameter's, not in the prompt: an agent without the tool never reads about it, and nothing is said twice. When you change a tool, change its description with it (`crates/gx-server/src/runtime/`, most of them in `tools.rs`). The guidance itself is in `prompt.rs`.

### Tool result compression

Long command output, web pages and API replies fill a context window first, so the model gets a compressed copy of them. The stored message keeps the whole result, and the chat shows it. It applies to `bash`, `script`, `grep`, `glob` and MCP tool calls, and to the `browser` tool's page text, script results, console and requests (snapshots stay whole, as the agent acts on what they name), when the result is 2 KB or longer:

- Terminal colours, progress bars drawn over themselves, trailing spaces, extra blank lines and the layout of JSON are removed, and a line repeated many times is shown once with a count.
- What is still over 16 KB keeps its start and end; the middle is replaced with a note and the lines in it that mention errors.
- The agent reads what was left out with the `tool_output` tool, from an offset or by pattern, without running the command again.
- Files opened with `read_file`, MCP tool schemas, skills, mail, memories and other agents' answers always arrive whole.

A result is compressed the same way in every request, so the prompt cache keeps matching. **Compress tool results** on the Harness tab turns it off (`harness.compress_results`: `false`). **Context** in a chat's run context on the web panel shows how many tokens it saved (`compressed` in the session's `context`).

### Scripts and toolkits

One `script` call runs a Python script the agent wrote. The script calls the agent's other tools, works through what they return and prints what the agent should see: only that output enters the context. It saves turns and tokens when a step takes many calls, or when the results only need filtering, joining or counting.

```python
hits = tools.grep(pattern="TODO", path="src").splitlines()
issues = tools.mcp(command="call github list_issues", args={"state": "open"}).json()
known = {i["title"] for i in issues}
print([h for h in hits if h.split("TODO", 1)[1].strip() not in known])
```

- `tools.<name>(…)` takes the tool's usual arguments by name and returns the text of its result, a `str` with `.json()` and `.images`. A failed or refused call raises `ToolError`. `parallel(fn, items)` runs a function on several items at a time.
- The agent lists the tools a script calls in `tools`; a call to any other is refused. Tools that show or ask something in the chat (`send_file`, `artifact`, `widget`, `message`, `delegate_task`, `update_plan`, `tool_output`, `request_secret`, `request_takeover`) cannot be called from a script.
- A script runs for up to 10 minutes (5 by default) and makes up to 1,000 calls, 8 at a time. Stopping the run ends it.
- It runs on the agent's computer, which needs `python3` (the standard images have it). Nodes and computers need no update.

Agents with the **Shell** tool group have it. **Scripts that call tools** on the Harness tab turns it off (`harness.scripts`: `false`).

**Policy.** Every call a script makes follows the tool policy, the hooks and the vault's masking, and is logged; the chat lists the calls under the script. A script can do what a shell command can, so its code (with its toolkits') is checked as a `script` call and as a `bash` command. When one of those checks asks, or a tool it lists may need approval under some rule, a person approves the whole script before it starts, with its code in front of them; its calls then run without asking again. A call the policy denies is refused even in an approved script. As with `bash`, patterns match text, so they guide an agent rather than confine it: deny or ask for `bash` as a whole where that matters.

**Toolkits** are tools an agent made for itself and others: Python functions in a skill. A skill's instructions may hold one block that opens with ` ```python toolkit `:

````markdown
Calls `grep`. Call `todos(path)` for the open TODOs under a folder.

```python toolkit
def todos(path):
    """The TODO lines under path."""
    return tools.grep(pattern="TODO", path=path).splitlines()
```
````

A script names the skill in `skills` and imports the module: `from toolkits import repo_todos` for the skill `repo-todos`. Toolkits are saved, reviewed, published and chosen per agent like any [skill](#skills): an agent makes them when it may write skills, and as drafts nobody can import them until someone publishes them.

### Context compaction

Before each model request the runtime estimates its size (about four characters per token, plus the tool definitions and the system prompt). When it would fill more than **Compact at** (default 75%) of the model's **context window**, the older part of the conversation is summarized by the agent's own model and replaced, for the model only, with that summary:

- The most recent turns stay whole: 15% of the window (6k–50k tokens), and at most half of the threshold.
- The cut always falls before an assistant message, so no tool result is separated from its call.
- The summary starts with the request still open, then keeps the user's other requests and preferences, facts and decisions (exact paths, ids and commands), the work done, the current state and the next steps. Passwords, tokens and keys are left out. A later compaction folds the earlier summary into the new one.
- Nothing is deleted: the chat shows every message with a marker where the model's view starts, the marker opens the summary, and an agent with memory can still read the original messages with `session_history` (`read` without a session id reads the current session).
- When the provider rejects a request as too long anyway, the runtime compacts and retries once. When summarizing fails, the model gets the user's messages from that part instead, and the run goes on.

**Context** in a chat's run context (the web panel's right column; on the iPhone, iPad and Mac the info button) shows what filled the window on the latest request: the system prompt Genesis X writes, the agent's instructions, its skills, its memory (with recalled memories), the tool definitions (and the largest of them), the compaction summary, messages, and tool calls with their results, then the free room and the **compaction buffer**, the part above **Compact at** kept free so compaction can run before the window is full. The counts use the same estimate as compaction, and it names the prompt tokens the provider counted. The runtime saves it on the session (`context` in `GET /api/sessions/{id}`) and sends it as a `context` event after each model call.

The context window is guessed from the model id (Claude 200k, GPT-5 400k, GPT-4.1 and Gemini 1M, others 128k); set it for models the panel does not know.

### Tool policy and approvals

**Tool policy** rules decide what each tool call may do: **allow** it, **ask** a person first, or **deny** it. Rules are checked in order and the first whose tool (a name, or `*`) and pattern match decides; **Everything else** (default allow) decides the rest. A pattern is a glob (`*`, `?`) over what the call is about:

| Tool | Pattern matches |
|---|---|
| `bash` | the command |
| `script` | the code; it is also checked as a `bash` command (see [Scripts and toolkits](#scripts-and-toolkits)) |
| `read_file`, `write_file`, `edit_file`, `glob`, `grep` | the path |
| `send_email` | each recipient (to, cc, bcc); the strictest decision wins |
| `read_email` | the action, with the folder and uid for `read` and `mark` (`read INBOX 42`) |
| `mcp` | the command line, e.g. `call github create_issue` |
| `browser` | the URL for `navigate` and `new_tab`, otherwise the action, e.g. `click`, `eval`, `upload` |
| `computer` | the action, e.g. `click`, `type` |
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

### Browser and desktop

The **Browser** tool group gives an agent the `browser` tool, the **Desktop** group the `computer` tool.

**`browser`** works from the page's text more than from pictures. Opening a page returns a *snapshot*: an outline of its headings, text and controls, in which every control has a short ref.

```
- heading "Sign in" [level=1]
- textbox "Email" [email, required] [e4]
- textbox "Password" [password, required] [e5]
- button "Continue" [e6]
- iframe "Pay" [e7] https://pay.example/form:
  - textbox "Card number" [e8]
```

The agent acts on refs (`click e6`) or CSS selectors, and each action returns what changed on the page, so it rarely has to read the page again. A ref belongs to its element: once that is gone, the ref fails instead of hitting something else. Refs also reach into iframes and open shadow roots.

| | Actions |
|---|---|
| Read | `navigate`, `snapshot` (narrowed by `query`, `selector`, `interactive` or `offset`), `get_text`, `screenshot` (of an element, or with the refs drawn on it) |
| Act | `click` (double, right, with keys held), `type` (`clear`, `submit`), `press`, `select`, `hover`, `drag`, `scroll`, `upload`; on canvases and maps, by coordinates |
| Wait and answer | `wait` for a text, an element or an address; `dialog` answers a confirm or prompt (plain alerts are closed and reported) |
| Move | `back`, `forward`, `reload`, `tabs`, `new_tab`, `switch_tab`, `close_tab` |
| Look inside | `eval`, `console`, `network` |

Downloads are saved to `~/Downloads`, and the result names the file. What a password or one-time code field holds, and any field the vault typed into, is shown only as filled.

**`computer`** uses the graphical desktop of a computer with a desktop image: mouse (with keys held, or pressed and let go separately), keyboard, `hold_key`, `scroll`, `wait`, and:

- `elements` lists the controls of the active window with the point to click for each, from the app's accessibility tree (GTK, Qt and most toolkits have one). It is surer than judging places on a screenshot. Browser windows are left to the `browser` tool.
- `zoom` shows a part of the screen enlarged; `windows` and `focus_window` find a window and bring it to the front.
- Every action returns a screenshot once the screen stands still, and says when nothing changed, which mostly means a click missed. Screenshots are at most 1568 pixels on the longer side; coordinates are those of the screenshot, whatever the screen's size.

Calls of one turn run in parallel, except those on the same computer's screen (`browser`, `computer`, and `credentials` filling something in): these run in the order the agent made them, and once one fails the rest of them are not run. So an agent can fill in a whole form in one turn.

The actions that came after `navigate`, `click`, `type`, `press`, `screenshot`, `get_text`, `eval` and `back` in the browser, and refs, `elements`, `zoom`, `windows`, `focus_window`, `hold_key`, `mouse_down`, `mouse_up`, triple clicks and held keys, need nodes (which report `gui_tools`) and computer images from this release. On older ones the call fails and says what to update.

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

**Skills** (sidebar) is the organization's library of instructions for kinds of tasks, in the SKILL.md format: a name, a description saying when to use the skill, and Markdown instructions. An agent's prompt lists only the name and description of each skill it sees (about 40 tokens each); when a task matches, the agent loads the full text with the `skill` tool. Org admins write skills, import a SKILL.md file (front matter with `name` and `description`), export them, and delete them. Skills are single files; Python functions agents call from scripts go in a [toolkit block](#scripts-and-toolkits), and other files they need on the agent's computers.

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
- **To another conversation the agent took part in**, by its id: a person's chat or API chat with the agent, a Telegram, Slack or plugin thread, or a chat room, anywhere in the organization, once the agent has said something there. `action: list` shows them latest first, with the id of the conversation it is in. Each conversation has an id of its own (`c-` and ten hex digits) that stays the same when `/new` starts a new session of it, so the agent can keep the id (in memory, in a schedule) and use it later; the message goes to the conversation's current session. It joins that session as the agent's own (a `<sent_from session=… kind=… title=… conversation=…>` block in front, which the chat shows as "From …"; `conversation` is there when it was sent from a conversation), is posted to the thread or room, and starts no run there: when the person answers, the agent reads it there. Sent while that session runs, it joins the history when the run ends. A conversation the agent never spoke in cannot be written to. Session ids from earlier versions still work: they reach that session's conversation.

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

The paperclip in a chat's message box (or dragging files onto the page, or pasting them) attaches files to the next message, up to 10 of at most 500 MB each. System administrators change the size limit under **Admin › Settings › Files** (1 MB to 10 GB); it applies to `send_file` as well. Files are stored in PostgreSQL in 4 MiB pieces and streamed in and out, so a large file never sits in the server's memory, but it does take its size in the database; an organization admin can keep new chat files in a bucket instead (see [Buckets (S3)](integrations.md#buckets-s3)). Everything sent, pictures, videos and other files alike, is copied onto the agent's main computer (its default one) when the message is sent, under `~/Downloads/` (a name that is already taken gets a short prefix), and the model reads a note with the file's name, type, size and path instead of the file, so it opens it with its own tools: `read_file` shows pictures, and for a video it can take frames with ffmpeg. Pictures (PNG, JPEG, GIF, WebP up to 5 MB) still show in the chat as sent; a picture sent without a name is called `photo-<date>-<time>`. When the agent has no computer, a picture goes to the model as an image, as before. When the computer is stopped or unreachable, the message still goes and the note says why the file is missing.

The chat shows attached files in the message; clicking one downloads it. The server keeps the file with the conversation, so it can be downloaded later even after the computer is gone, and deletes it with the conversation. Uploads that no message carried are removed after a day.

API callers upload first and then send: `POST /api/sessions/{id}/attachments?name=report.pdf` with the file as the body and its type as `Content-Type` returns `{ id, name, media_type, size }`; `POST /api/sessions/{id}/messages` with `"attachments": [id, …]` sends them. `GET /api/attachments/{id}` downloads a file for anyone who can open its chat. API keys with the `run` scope can upload.

### Files from the agent

Agents with the `shell` or `files` tools also get `send_file`. It reads a file from one of the agent's computers (`path`, relative to the home directory unless absolute; `name` to rename it; `computer` to pick the computer) and sends it to the person, up to the same size limit. Slack and Telegram take smaller files (100 MB and 50 MB here), and a file over that is reported in the conversation instead. A folder has to be packed into one archive first. The chat shows the file under the call with a **Download** button, and pictures with a preview. In a channel conversation (Telegram, Slack, or a plugin channel whose bridge can send files), the file follows the agent's reply as a document or an upload; if that fails, the conversation is told which file did not arrive. The server keeps the file with the conversation, like attachments, and `GET /api/attachments/{id}` downloads it. The tool result's `file` part (`{ "type": "file", id, name, media_type, size }`) carries its id; the model reads only the result's text. Subagents do not get the tool, because nobody reads their sessions as a chat.

### Artifacts

Agents with the `artifacts` tool group (new agents get it, with `shell` and `files`) keep substantial work in an artifact instead of their reply: a page, a report, a diagram, a small app or a long piece of code the person will look at, change or pass on. The `artifact` tool creates one (`id`, a short slug the agent picks; `type`: `html`, `react`, `markdown`, `mermaid`, `svg` or `code` with a `language`; `title`; `content`), changes it by replacing one exact passage (`update`), replaces its whole content (`rewrite`), or reads it back (`view`), for instance after the conversation was compacted. Every change is a new version; artifacts are capped at 1 MiB, 50 to a conversation and 300 versions each.

The chat shows a card under the call and opens the artifact in a panel beside the conversation, with Preview and Code, the version history, Copy, Download and Share. The Artifacts page lists your own artifacts and, under Shared with me, those other members shared, with a search and a kind filter; `/artifacts/{id}` opens one on its own. On the iPhone, the card opens the artifact full screen with the same controls. React artifacts load React 18, Tailwind and other packages from esm.sh; Mermaid diagrams load Mermaid; any page may load scripts, styles and fonts from cdnjs, jsDelivr, unpkg, esm.sh and Google Fonts, and nothing else.

**Sharing.** An artifact starts private: the person whose conversation made it, and the organization's admins. Its owner (or an admin) can share it with the whole organization, or with anyone who has the link: `/s/{token}` shows the latest version without signing in, under the organization's and the agent's name, with Preview, Code and Download. Add `?no_header` to the link (`/s/{token}?no_header`) to show only the artifact, without the bar, the Download button and the "Made with Genesis X" line; `?no_header&view=code` shows only its code. Reset link makes a new token, so the old link stops working; making it private again does the same. Changes are in the audit log (`artifact.share`, `artifact.delete`).

**Isolation.** An artifact is code the model wrote, so it never runs with the panel's privileges. Every rendered document is served with `Content-Security-Policy: sandbox allow-scripts …` (an opaque origin, so its scripts cannot read the panel's cookies or call the API as the person) and a `default-src 'none'` policy that allows only the CDNs above, and it is shown in an `<iframe sandbox>` without `allow-same-origin`. Markdown, SVG and code pages also forbid scripts altogether, so raw HTML in a document stays inert. The public page itself runs no script, sends `Referrer-Policy: no-referrer` and asks search engines not to index it.

API: `GET /api/orgs/{org}/artifacts?scope=mine|shared&q=&kind=`, `GET /api/sessions/{id}/artifacts`, `GET|DELETE /api/artifacts/{id}`, `GET /api/artifacts/{id}/versions/{v}` (the source), `GET /api/artifacts/{id}/document?v=` (the rendered page), `GET /api/artifacts/{id}/download?v=`, and `PUT /api/artifacts/{id}/share {"share": "private"|"org"|"public", "reset_link": bool}`. The session's event stream sends `{"type": "artifact", "artifact": {id, slug, title, kind, version}}` after every change.

### Widgets

Agents make Home Screen, Lock Screen and Mac desktop widgets for the person they are working for, as Claude does: ask for "a widget with Seoul's weather" in a chat (or with **Make a widget** on the Widgets page, which starts that chat), and the agent designs it, fills it with data and keeps it up to date. Every agent in a conversation with a person (chats, tasks, API and schedule sessions, and their subagents) has the `widget` tool; no tool group turns it on.

WidgetKit runs no code or web pages, so a widget is a declarative JSON layout, not HTML: stacks (`vstack`, `hstack`, `zstack`), `text`, `icon` (about 90 names, drawn as SF Symbols on Apple devices and lucide icons in the panel), `gauge`, `progress`, `chart` (line or bar), `list`, `date` (relative, timer, time, date), `spacer` and `divider`, with `{{bindings}}` into the widget's data, an `if` on any node, and one layout per size if the agent wants (`small`, `medium`, `large`, `extra_large`, and `circular`, `rectangular` and `inline` on the Lock Screen). The tool's `guide` action gives the agent the whole format, its sizes and sizing rules; `create` and `update` check a layout strictly and say which bindings have no data yet. A person has at most 30 widgets in an organization, and an agent changes or deletes only the widgets it made.

**Components.** Agents build widgets from ready-made parts instead of writing every node: `{"type": "component", "name": "metric", "props": {"label": "CPU", "value": "{{cpu}}%"}}` goes anywhere a node does. Built in are `header`, `metric`, `stat`, `progress_row`, `ring`, `trend`, `rows`, `agenda`, `badge`, `countdown`, `updated`, `card`, `columns` and `weather`. Agents also make components of their own (`create_component`: the props it takes, the node it draws with `{{props.name}}` in it, and an example), when you ask for one (**Make a component** on the Widgets page, under Components) or when they need a part again. A component belongs to the person it was made for, as widgets do, and every agent working for them can use it; only the agent that made it changes it, and you can delete it on the page. A person has at most 100 in an organization.

The server replaces components with the nodes they draw when a widget is saved, so the panel, the apps and the Home Screen draw a plain layout and need no update for a new component. The widget keeps the layout as written too (`source`). Changing a component draws every widget that uses it again, and is refused if one of them, or another component, would no longer draw. Deleting one leaves the widgets that use it as they look; one that another component uses cannot be deleted.

**Keeping it fresh.** The agent sets the data with `set_data` (merged into what is there), when asked or from a schedule of its own. Or it gives the widget a refresh command: a shell command on one of its computers that prints the data as one JSON object, run by the server every 1 to 1440 minutes (60 s at most), with no model call. Before every run the server checks that the computer is still attached to the agent and the agent still has its `shell` tools; failures show on the widget's page. People can change how often it runs, pause it or run it now, but only the agent changes the command.

**Where it shows.** The panel's Widgets page lists your widgets drawn as they look on a phone; the chat shows a widget under the call that made it. The iPhone, iPad and Mac apps add the widgets: **Custom widget** (pick one of yours in its settings), **Approvals** (also on the Lock Screen), **Agents** and **Ask an agent**. They use the server and sign-in the app is on and open the app at the right place (`genesisx://` links). See `ios/README.md`.

API: `GET /api/orgs/{org}/widgets` (yours), `GET|PATCH|DELETE /api/widgets/{id}` (`PATCH` takes `name`, `description`, `layout`, `data` and `every_minutes`, null pausing the refresh), `POST /api/widgets/{id}/refresh`, `GET /api/orgs/{org}/widget-components` (yours and the built-in ones, each with a `preview` to draw), `GET|DELETE /api/widget-components/{id}`, and `GET /api/orgs/{org}/widgets/home` (approvals waiting, the agents and whether they are working, for the built-in widgets). A widget's `layout` has its components drawn already; a `layout` sent with `PATCH` may use them. The format and its checks are in `crates/gx-server/src/widgets.rs`; `design/widgets/samples.json` has six examples. Components are in `widget_components.rs` beside it, the built-in ones in `widget_components.json`: one added there also needs a `widgets.component.<name>` line in `web/src/i18n`.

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

- **From a plugin**: install a plugin that offers a channel, such as `matrix` from the official repository, and the service shows up under **Add channel** with the settings it needs (for Matrix: the homeserver, and the bot account's user and password or an access token; with a password the bridge signs in by itself, as one device called "Genesis X", and signs in again when that session ends). The plugin's bridge, an MCP server, does the talking: Genesis X runs it on the agent's default computer (or calls it over HTTP), long-polls it for messages and asks it to post replies. Turning the plugin off pauses the channel; removing it removes the channel. The Matrix bridge joins rooms it is invited to, answers every message in a direct chat and, in rooms, mentions, replies to it and threads it was mentioned in; it cannot read end-to-end encrypted rooms and says so.

Only allowed people get answers. On Telegram, list user ids or `@usernames`; an empty list allows nobody. On Slack, list member ids; an empty list allows anyone in the workspace. On a plugin channel, list the service's user ids (for Matrix, `@name:server`); an empty list allows nobody unless the plugin marks its channel `open`. **Allow everyone** answers anyone who writes, whoever is listed, on any service (on a public Telegram bot that is anyone on Telegram); the form warns that they can all use the agent's tools, computers and budget. People who wrote but are not allowed are listed under **Not allowed yet**, with an **Allow** button. Runs from channels are unattended for approvals (Harness → Approvals → Unattended runs). Tokens are stored encrypted.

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

Plugins can also bring **command hooks** that run on the agent's computer before and after tool calls and may refuse a call, change its input or replace its output: see [Plugins › Hooks](plugins.md#hooks). They run before these webhooks, which see the call as the plugin hooks left it.
