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

Plugins can add APIs of their own under `/api/orgs/{org}/plugin-api/{plugin}/…`; keys with the scope `apis` call those and nothing else. See [HTTP API](plugins.md#http-api). The official `model-gateway` plugin gives other apps the organization's models and model rules through an OpenAI-compatible API.
