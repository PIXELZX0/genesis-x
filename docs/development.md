# Development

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

An iPhone, iPad and Mac app lives in `ios/`: a native SwiftUI client for the same API, with an Apple Watch app inside the iPhone app. See [ios/README.md](../ios/README.md) to build it and install it on your devices.

An Android app lives in `android/`: a Jetpack Compose client for the same API, with home-screen widgets, agent access and vault autofill. See [android/README.md](../android/README.md) to build it; CI builds a signed APK for each release.

A Firefox and Chrome extension lives in `web/extension/`: the panel's chat in the browser's side panel, and the agents' `user_browser` tool. See [web/extension/README.md](../web/extension/README.md).

The panel is available in English and Korean. It follows the browser language, and the account menu at the bottom of the sidebar switches it. Strings live in `web/src/i18n/`.

The panel draws its own controls, so they look and work the same in every browser. Use these instead of the browser's:

| Instead of | Use |
|---|---|
| `confirm()`, `prompt()`, `alert()` | `await askConfirm(…)`, `await askText(…)`, `showError(…)` from `components/dialogs.tsx` |
| `<select>` | `Select` from `components/Select.tsx`; `AgentSelect` from `components/Character.tsx` for agents. Typing searches every list; pass `search` for lists that grow with what people add |
| `<input list>` with `<datalist>` | `SuggestInput` from `components/Select.tsx` |
| `<input type="range">`, `<input type="color">` | `Slider` from `components/ui.tsx`, `ColorWell` from `components/ColorWell.tsx` |

`required` and `type="email"` still work on a form's fields: `components/FieldErrors.tsx` shows what is wrong in place of the browser's bubble.

Each page is a file of its own, so the panel opens without waiting for the others: add one in `App.tsx` with `page(path, () => import(…))` (`page.ts`). Load a component that brings a large library with it through `apart(…)` (`apart.tsx`), as the terminal and the remote desktop are. `npm run build` also writes a Brotli and a gzip copy of each file; the server sends the smallest one the browser takes.

## Current limitations

- The control plane assumes a **single instance**. The task queue is in Postgres and could scale out, but node connections and the event bus live in process memory.
- Computers are containers (docker/podman) or whole nodes. Firecracker/QEMU can be added through the `VmProvider` trait.
- The `local` provider has no isolation; use it for development only.
- `chatgpt_codex` uses the backend of the Codex clients, not a public API. It can change without notice, and its use is subject to OpenAI's terms.
