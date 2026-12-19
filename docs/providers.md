# Model providers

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
