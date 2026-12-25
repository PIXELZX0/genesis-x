# External API

```bash
# Create a key under Panel › API Keys (scope: run)
curl -X POST $GX/api/agents/$AGENT/tasks -H "Authorization: Bearer $KEY" \
     -H 'content-type: application/json' -d '{"prompt":"Summarize the error logs from yesterday"}'
# → {"session_id": "...", "status": "queued"}
curl $GX/api/sessions/$SESSION -H "Authorization: Bearer $KEY"   # status, result, messages
```

Call webhooks with `POST /hooks/{id}` and an `X-GX-Secret` header. Prompt templates can use `{{body}}` and `{{body.a.b}}`.
Live events stream from `GET /api/sessions/{id}/events` (WebSocket).

## Reviewing from an MCP client

`POST /api/review-mcp` is an MCP server (Streamable HTTP) for what waits for a person's review: tool calls waiting for approval, requests for a secret or a screen takeover, memory changes proposed after a session, and skills agents drafted or want changed. Sign in with an API key with full access (`*`); the MCP client then sees and decides what the key's owner may, and the decisions are in the audit log.

```bash
claude mcp add --transport http genesis-x-review $GX/api/review-mcp --header "Authorization: Bearer $KEY"
```

| Tool | What it does |
|---|---|
| `list_reviews` | Everything waiting, or one `type`: `call`, `memory` or `skill` |
| `get_review` | One item in full, with a skill's instructions |
| `decide_review` | `approve: true` or `false`; a `note` for a call tells the agent why |

A request for a secret can only be rejected here: give the secret in the panel. ### A review agent

An agent with this server among its MCP servers (HTTP, `…/api/review-mcp`, header `Authorization: Bearer <key>`, added by a person) is a review agent: it decides with the rights of the key's owner. Give it instructions that say what it may approve. Anyone who can talk to it can have it decide, so give the server only to agents meant for this.

When 100 or more items wait for its review, the server starts it by itself in a new session. It starts again an hour after the last start at the earliest, and not while that session is still running or waiting. What a review agent itself waits with is left to people.
