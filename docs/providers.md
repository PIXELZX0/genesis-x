# Model providers

Pick one under **Providers › Add provider**; keys and credentials are stored encrypted. If the model list is left empty, the server asks the provider for its list, keeps it however long it is (Venice, OpenRouter and Experiential have hundreds of models) and reads it again every day and when you test the connection; the model fields search it. Only models that chat are listed. Any other model id can be typed. With a list of more than 60 models no model is chosen for you.

| Provider | `kind` | Secret | Notes |
|---|---|---|---|
| Anthropic | `anthropic` | API key | Prompt caching, effort |
| OpenAI | `openai` | API key | Every model through the Responses API (reasoning kept between turns, effort). Speech, image, embedding and moderation models are left out of the model list. Embeddings: `text-embedding-3-small`. Speech to text, live too |
| Google Gemini | `gemini` | AI Studio API key | effort → thinking level. Embeddings, and speech to text, live too |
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
| Vercel AI Gateway | `vercel` | AI Gateway API key | Chat Completions; model ids are `creator/model`. Limits from its model list. Embeddings: `openai/text-embedding-3-small` |
| SubQ | `subq` | API key | Chat Completions (Savant, 4M-token context). Its encrypted reasoning (`rt1.…`) is kept and sent back unchanged, never shown; effort → `reasoning_effort`. Snap (Decisions API only) is left out |
| Groq | `groq` | API key | Chat Completions; Whisper, TTS and guard models are left out of the model list. Speech to text: `whisper-large-v3-turbo` |
| Cerebras | `cerebras` | API key | Chat Completions; reasoning is shown and sent back as `reasoning` |
| DeepSeek | `deepseek` | API key | Chat Completions; `reasoning_content` is shown and sent back on every assistant message (the API refuses a request with tools without it); effort → `reasoning_effort` |
| Moonshot (Kimi) | `moonshot` | API key | Chat Completions; `reasoning_content` is shown and sent back; effort → `reasoning_effort` low/high/max |
| Z.ai (GLM) | `zai` | API key | Chat Completions; `reasoning_content` is shown and sent back; effort → `reasoning_effort` low/high/max. For the GLM Coding Plan set the custom endpoint to `https://api.z.ai/api/coding/paas/v4` |
| Canopy Wave | `canopywave` | Model API key | Chat Completions; model ids are `vendor/model`. `reasoning_content` is shown and sent back; effort is not sent. Limits from its model list |
| Coral Bricks | `coralbricks` | API key | Chat Completions; `reasoning_content` is shown and sent back; effort → `reasoning_effort` low/high/max (Ergo: high). Its DeepSeek does not reason unless asked, so agents that set no effort send high |
| OpenAI-compatible | `openai_compat` | API key (optional) | Base URL required (vLLM, Ollama, …) |
| Voyage AI | `voyage` | API key | Embeddings only; agents cannot chat with it |
| ElevenLabs | `elevenlabs` | API key with Speech to Text and Text to Speech access | Speech only: Scribe (recordings and live) and text to speech; agents cannot chat with it |
| Cohere | `cohere` | API key | Speech to text only (Cohere Transcribe); agents cannot chat with it |
| DashScope | `dashscope` | Alibaba Cloud Model Studio API key (international) | Speech only: Qwen3-ASR and Qwen3-TTS; agents cannot chat with it. For a key of another region set the custom endpoint |
| TypeSafe | `typesafe` | API key | [Routing](#routers) only: its System One models (Jev) decide and write no text; agents cannot chat with it. Default `jev-latest` |
| From a plugin | `plugin` | As the plugin says | An API described by a plugin that is installed for the whole organization; see [Model providers](plugins.md#model-providers) |
| Echo | `echo` | none | Offline testing only: not offered under Add provider; create it through the API (`POST /api/orgs/{org}/providers` with `"kind": "echo"`) |

**Usage and limits** on the Providers page shows each provider's use, counted from the calls Genesis X made (requests and tokens in the last 5 hours, 7 days and 30 days, kept 35 days), and, where the provider reports it, what is left:

- **ChatGPT (Codex)**: the plan's 5-hour and weekly windows, as a percent used with the reset time (`backend-api/wham/usage`, what the Codex CLI reads; not a published API, so it may change).
- **OpenCode Go**: the rolling 5-hour, weekly (Monday 00:00 UTC) and monthly limits, from `/v1/usage` under the Go endpoint.
- **Venice**: the key's USD balance, DIEM (resets each epoch) and bundled credits, from `/api/v1/api_keys/rate_limits`.
- **DeepSeek**: the balance per currency, from `/user/balance`.
- **Moonshot (Kimi)**: the available USD balance, from `/v1/users/me/balance`.
- **Coral Bricks**: the prepaid USD balance less pending spend, from `/v1/quota`.

Other providers have no such endpoint. The server asks at most once a minute per provider (**Refresh** asks again after 10 seconds). `GET /api/orgs/{org}/providers/usage[?refresh=true]` gives the same.

Gateways and Anthropic can point at another address with **Custom endpoint** (for example a self-hosted OrcaRouter Lite).

### Limits per provider

**Limits** in a provider's row caps how much agents may use it, all of them together. Empty means no limit.

| Limit | `limits` field | Counts |
|---|---|---|
| Requests at the same time | `max_concurrent` | Model responses running at once. A place is held only while the model answers, not while tools run |
| Requests per minute | `requests_per_minute` | Requests started in the last 60 seconds |
| Tokens per minute | `tokens_per_minute` | Input and output tokens of the last 60 seconds, cached input included. An estimate (about four characters a token) until the answer says what it was. A request larger than the whole limit runs alone |
| Requests per day | `requests_per_day` | Answered requests of the last 24 hours, plus those running |
| Longest wait | `max_wait_secs` | How long a request waits for room, 0–3600 seconds (default 300). 0 never waits |

A request over a limit waits its turn, first come, first served; the chat says so meanwhile. When the longest wait is over, or the day is used up, the run moves on to another model (a model rule's or a fallback) or ends with an error that names the limit. Agent turns, compaction, memory and skill reviews, the eval judge, routers and embeddings count toward the limits; speech to text, **Test** and the model list do not. An embedding waits at most 10 seconds, then the search goes by keywords. The last minute and the running requests are counted in memory, so a restart of the server starts them from zero. Repeats the server makes itself after a 429 or 5xx are not counted again.

**Usage and limits** shows how many requests run and wait right now, and the last minute, beside the limits. In the API, `PATCH /api/providers/{id}` with `{"limits": {"max_concurrent": 2, "requests_per_minute": 60}}` replaces all of a provider's limits (`{}` clears them), `POST /api/orgs/{org}/providers` takes `limits` too, and the lists return them.

### Model rules

A **model rule** is a small graph of models, of one or several providers, under a name. Admins draw it on a canvas (**Providers › Model rules**); members can look at it. In an agent's **Settings**, pick the rule in place of a provider; everyone who may edit the agent can choose any rule of the organization. A change to a rule reaches all its agents with their next run.

Every request comes in at **Request** and follows the wires:

- A **model** node has two outputs. A run that is on the model leaves along **fails** when it fails (the errors that move on are those of [model fallbacks](agents.md#model-fallbacks-and-budgets)) and along **at limit** when its provider has no room under the limits above. The two can lead to different models.
- A **split** node gives each conversation one of its branches, as often as the branch's weight (1–100) says. The conversation stays on that branch, so the prompt cache keeps working.
- A **router** node has a System One model read each message and pick one of its routes; see [Routers](#routers).

Without a wire on **fails**, another branch of a split or route of a router on the way takes over, then the models that were passed over only because they were full, then the agent's own model fallbacks. Without a wire on **at limit**, another branch of a split takes over when the split says **Another branch** (`next`, the default), and the next likeliest route of a router when it says **Next likeliest** (`next` too); with **Wait** (`wait`), and outside splits and routers, the run waits for room up to the provider's longest wait, which then counts as a failure. When every model along the **at limit** wires is full, the run takes whichever has room first. Wires may lead back: a model that failed is not tried again in the same run. A run that moved on stays on that model until it ends; the next run starts from the rule again.

On the canvas, **+** at an output adds what comes next; drag from an output to a node to connect it, or onto the canvas to add one there. Point at a wire to insert a node into it or delete it. The panel beside the canvas sets the same connections without dragging. Undo is <kbd>Ctrl</kbd>/<kbd>⌘</kbd> + <kbd>Z</kbd>, save <kbd>Ctrl</kbd>/<kbd>⌘</kbd> + <kbd>S</kbd>, duplicate <kbd>Ctrl</kbd>/<kbd>⌘</kbd> + <kbd>D</kbd>. Changes that are not saved stay in the browser tab.

The agent also carries the rule's first model as its `credential_id` and `model`: apps that do not know rules show it, and the agent goes on with it when the rule is deleted. Saving another model there takes the agent off the rule. Models of a deleted provider stay on the canvas, marked, and runs pass them over as if they had failed.

In the API: `GET` and `POST /api/orgs/{org}/model-rules`, `PUT` and `DELETE /api/model-rules/{id}`; `PUT` replaces the rule. The body is its name and graph:

```json
{
  "name": "Main",
  "graph": {
    "nodes": [
      { "id": "start", "type": "start" },
      { "id": "spread", "type": "split", "weights": [3, 1], "on_limit": "next" },
      { "id": "a", "type": "model", "credential_id": "…", "model": "…" },
      { "id": "b", "type": "model", "credential_id": "…", "model": "…" }
    ],
    "edges": [
      { "from": "start", "port": "out", "to": "spread" },
      { "from": "spread", "port": "0", "to": "a" },
      { "from": "spread", "port": "1", "to": "b" },
      { "from": "a", "port": "fail", "to": "b" }
    ]
  }
}
```

Wires leave from `out` of the start, `fail` and `limit` of a model, the index of a branch of a split, and the index of a route or `else` of a router; each output has at most one. A rule has up to 40 nodes, exactly one of them the start, and a split up to 10 branches. Nodes may have an `x` and `y`; without any the canvas lays them out. The answer also lists `models`, those requests can reach. Agents take `model_rule_id` when they are created and changed; `null` goes back to `credential_id` and `model`.

### Routers

A **router** in a model rule sends each message to the model that suits it: hard work to a strong model, small talk to a fast one. A **System One** model decides. Such a model (a decision model) reads the message and a question with named answers, and says how likely each answer is; it writes no text, so it is fast and cheap. These providers have them:

| Provider | Models |
|---|---|
| TypeSafe | `jev-latest` (default), `jev-preview`, or a version such as `jev-1.16` |
| OpenRouter, OrcaRouter | `typesafe/jev-1.13` (default), or another decision model |
| Coral Bricks | `clef-2` (default): Cloudflare's Clef 2, up to 16,384 tokens a request |
| Venice | `jev-latest` (default), or another decision model, such as `clef-api` |
| Vercel AI Gateway | `typesafe-ai/jev` (default), or another decision model, through its TypeSafe-compatible API |
| OpenCode Zen and Go | `jev-1.16` (default), or another decision model, such as `gemini-decision-2` |
| Experiential | `jev-latest` (default), or another decision model, such as `clef` |
| OpenAI-compatible | what the server offers at `/systemone` under the base URL: Ollama 0.35 or later (`http://…:11434/v1`) with `nimble` or `clef` |
| Echo | `echo`, for tests: it takes the first route whose name is in the message |

`typesafe/jev-router` on OpenRouter is not one of them: it is a model that chats, for model nodes.

Give each **route** a name and say **which requests go there**; the model reads both. The **question** is optional (“Which route fits this request best?”). With **How likely a route has to be** above 0%, a message whose likeliest route stays below it leaves along **else**. So does one the model did not decide: an error, no room under its provider's limits within 5 seconds, or no answer within 15 seconds. The run never fails because of its router. When the likeliest route has no wire, **else** is taken too; without a wire on **else**, the likeliest route that has one. **Try a message** shows the probabilities and where a message goes, before the rule is saved.

The router decides once per run, as the message arrives, and the run stays on that route's model until it ends, tool calls and approvals included. When that model fails, the next likeliest route takes over, and **else** last. As the next message may go to another model, a long conversation can lose its prompt cache; to keep conversations on one model, use a split.

What the router's provider gets: the last message (up to 24,000 bytes), the names and types of its attachments, up to four messages before it (1,500 bytes each), the question, and the routes. It gets no tool calls, tool results or files. Memory and skill reviews and the eval judge go through the router as well, with their own request and instructions. The tokens count toward the agent's budget and the provider's use and limits; those of **Try a message** do not.

In the graph:

```json
{
  "id": "r", "type": "router", "credential_id": "…", "model": "jev-latest",
  "instructions": "",
  "routes": [
    { "name": "Hard", "description": "Coding, analysis, planning" },
    { "name": "Simple", "description": "Greetings, short questions" }
  ],
  "min_probability": 0.6, "on_limit": "next"
}
```

Its outputs are `0`, `1`, … and `else`. It has 2 to 10 routes with names of their own (up to 60 characters), descriptions of up to 500 and a question of up to 2,000 characters. `POST /api/orgs/{org}/model-rules/try-router` with `{"router": {…}, "text": "…"}` (admins) answers with `probabilities`, in the order of the routes, and `latency_ms`.

### Embeddings and speech

**Embeddings** (agent memory) use one provider and model per organization. Supported: Voyage AI (default `voyage-4`; also `voyage-4-large`, `voyage-4-lite`, `voyage-code-4`, `voyage-3.5`, …, sent with `input_type` query or document), Gemini and Vertex AI (default `gemini-embedding-001`), Bedrock (`amazon.titan-embed-text-v2:0`, or `cohere.*`), OpenCode Zen and Go (default `qwen3-embedding-8b`; the panel lists the embedding models your plan offers, such as `text-embedding-3-small` and `gemini-embedding-2`), and the OpenAI-compatible `/embeddings` endpoint of other gateways and `openai_compat` (OpenRouter, Vercel and OrcaRouter default `openai/text-embedding-3-small`, OpenAI and Experiential `text-embedding-3-small`, Venice `text-embedding-bge-m3`). Anthropic, ChatGPT (Codex), ElevenLabs, Cohere, DashScope, SubQ, Groq, Cerebras, DeepSeek, Moonshot, Z.ai, Canopy Wave, Coral Bricks and TypeSafe have no embeddings API. Changing the model re-embeds memories as agents next use them.

**Speech to text** also uses one provider and model per organization (**Providers › Speech to text**), with an optional language (an ISO-639 code such as `ko`; empty detects it). It need not be the provider agents chat with. People dictate with the microphone button in the panel's chats, the iPhone, iPad and Mac app, and the Apple Watch app, and voice notes sent to agents on Telegram reach them as `(voice message) …` text.

| Provider | Recordings | Live dictation |
|---|---|---|
| ElevenLabs | `scribe_v2` (default), `scribe_v3` | `scribe_v2_realtime` (default), `scribe_v3_live`: words appear while people speak |
| OpenAI | `gpt-transcribe` (default) | `gpt-live-transcribe` (default), `gpt-transcribe`, `gpt-realtime-whisper` |
| Google Gemini | `gemini-transcribe-1` (default) | `gemini-transcribe-live-1` (default); Google ends a session after 10 minutes |
| Vertex AI | `gemini-transcribe-1` (default), in Google's `us` and `eu` only: the region `global` uses `us`, and other parts of the world are refused | none: the text appears when they stop |
| Groq | `whisper-large-v3-turbo` (default), `whisper-large-v3` | none |
| OpenRouter | `openai/gpt-transcribe` (default), or another transcription model | none |
| Vercel AI Gateway | `openai/gpt-transcribe` (default), or another transcription model that takes recordings | none |
| Venice | `openai/whisper-large-v3` (default); its Parakeet hears European languages only | none |
| OpenCode Zen | `gpt-transcribe` (default), or another transcription model | none |
| Coral Bricks | `whisper-large-v3-turbo` (default), `qwen3-asr-1.7b`, `cohere-transcribe-2.0`, and their `-value` and `-fast` tiers | none |
| Experiential | `gpt-transcribe` (default), or another transcription model | none |
| OpenAI-compatible | `whisper-1` (default), or what the server offers at `/audio/transcriptions` | none |
| Cohere | `cohere-transcribe-2.0` (default), `cohere-transcribe-2.0-nano`, `cohere-transcribe-03-2026`; WebM and MP4 recordings are converted by the server, which may not then pass 25 MB | none |
| DashScope | `qwen3-asr-flash` (default); up to 7 MB a recording | none |
| Echo | returns text bytes as they are, for tests | the same, live |

Z.ai's transcription takes only WAV and MP3 of up to 30 seconds, which is not what browsers and phones record, so it is not offered.

**Model types.** A model that chats cannot embed or route, and many that transcribe live take no recordings. The fields suggest only models of the type they need (`GET /api/providers/{id}/suggested-models?for=embedding`, `?for=decision`, or `?for=speech`, which answers with `models` and `live_models`), and saving refuses a model known to be of another type, saying what it is. The type comes from the provider's model list where it states one (OpenRouter, Vercel, Venice, OpenCode Zen and Go, OrcaRouter, Bedrock, Gemini). Two providers keep it in a second list, which is read too: Coral Bricks' `/v1/models` has only the models that chat, and its public catalog (`coralbricks.ai/api/public/models`) all of them with their types; Experiential says in its OpenRouter-style list (`/api/v1/models`) what goes in and comes out of each model. Otherwise it comes from the model's name (`whisper-…`, `…-embedding-…`, `jev-…`). When neither tells, as with a model of your own behind an OpenAI-compatible endpoint, the trial decides: saving embeds a sentence, transcribes half a second of silence and opens a live session. If a live model you left empty (the default) does not open, the setting is saved without live dictation and people record instead; one you typed in has to work.

Live dictation goes through the control plane, so the provider's key never reaches a browser or device: the client opens `GET /api/orgs/{org}/speech/live?sample_rate=16000` (WebSocket), sends 16-bit little-endian mono PCM as binary messages and `{"type":"commit"}` or `{"type":"stop"}`, and gets `ready`, `partial` and `final` messages. Recordings go to `POST /api/orgs/{org}/speech/transcribe` as the request body (up to 25 MB), and the answer is `{"text": …}`. One live dictation runs for at most 15 minutes.

### Text to speech

**Text to speech** (**Providers › Text to speech**) is the organization's voice: one provider, model and voice. With it, people get **Listen** under each reply in the panel and the iPhone, iPad, Mac and Android apps, and agents in chats get the `speak` tool to [send voice messages](agents.md#files). Saving speaks a short sample, and **Play sample** lets you hear it.

| Provider | Models | Audio |
|---|---|---|
| DashScope | `qwen3-tts-flash` (default), other `qwen3-tts-…` models | WAV |
| ElevenLabs | `eleven_flash_v2_5` (default), `eleven_multilingual_v2`, …; the voices are those of your account | MP3 |
| Google Gemini, Vertex AI | `gemini-3.8-flash-tts` (default) | WAV |
| Vercel AI Gateway | `google/gemini-3.8-flash-tts` (default) | as the model answers |
| OpenRouter | `qwen/qwen3-tts-1.7b` (default), or another speech model | MP3, or WAV for models that only answer PCM |
| Groq | `canopylabs/orpheus-v1-english` (default), `canopylabs/orpheus-arabic-saudi` | WAV |
| Venice | `tts-qwen3-1-7b` (default), or another speech model | MP3 |
| OpenCode Zen | `gemini-3.8-flash-tts` (default), or another speech model | MP3, or WAV for Google's |
| Coral Bricks | `qwen3-tts` (default), `qwen3-tts-value`, `qwen3-tts-fast` | MP3 |
| Experiential | `eleven_flash_v2_5` (default), or another speech model | MP3, or WAV for Google's |
| OpenAI-compatible | what the server offers at `/audio/speech`, such as `Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice` (default) | MP3 |

OpenAI itself is not offered: its `/audio/speech` models stop on 2027-01-06. An empty voice means the model's default. Markdown is taken out before a reply is read aloud, long text is spoken in pieces and joined, and one request takes at most 10,000 characters. The API is `PUT /api/orgs/{org}/speech/voice` with `{"credential_id": …, "model": …, "voice": …}` (admins; `"credential_id": null` turns it off) and `POST /api/orgs/{org}/speech/synthesize` with `{"text": …}`, which answers with the audio.
