# Genesis X

여러 AI 에이전트를 만들고 운영하는 Rust 플랫폼이에요. **에이전트가 쓰는 도구는 전부 VM 위에서 실행돼요.**
VM 개수에는 제한이 없고, 여러 호스트(노드)에 나눠 배치돼요.

```
Browser (React 패널) ──HTTP/WS──► gx-server ─ PostgreSQL
                                    │  API · 인증/RBAC · 에이전트 런타임 · 스케줄러 · LLM
                                    ▲  WebSocket (노드가 서버로 접속하므로 NAT 뒤에 있어도 돼요)
                              gx-node (호스트마다 1개) ── docker/podman ── VM ── gx-vm
                                                                          shell · files · browser(CDP)
                                                                          desktop(xdotool) · PTY · VNC · MCP(stdio)
```

| crate | 역할 |
|---|---|
| `gx-server` | 컨트롤 플레인. REST/WS API, 세션 쿠키·API 키 인증, 조직/팀 RBAC, 작업 큐(Postgres `SKIP LOCKED`), 에이전트 루프, cron, 웹훅, 패널(`web/dist` 내장) |
| `gx-node` | 노드 데몬. `VmProvider`(docker, podman, 개발용 `local`)로 VM을 만들고, 서버와의 단일 WebSocket으로 요청과 터미널/VNC 스트림을 중계해요 |
| `gx-vm` | VM 안에서 도는 데몬. exec, 파일, 브라우저, 데스크톱, PTY, VNC 브리지, stdio MCP |
| `gx-llm` | 모델 클라이언트. Anthropic Messages, OpenAI Chat Completions·Responses, Gemini generateContent, Bedrock Converse 형식을 스트리밍하고, 제공자별 엔드포인트·인증을 골라요(아래 [모델 제공자](#모델-제공자)) |
| `gx-proto` | 서버↔노드↔게스트 공용 메시지 |

## 핵심 규칙

- 에이전트는 **VM이 최소 1개** 있어야 생성·실행돼요. 최대 개수 제한은 없어요. 마지막 VM은 떼어 내거나 지울 수 없어요.
- 에이전트별 권한:
  - `vm_select`: 도구 호출마다 `vm_id`로 실행할 VM을 골라요.
  - `vm_create`: 팀 쿼터 안에서 VM을 새로 만들고 자기에게 연결해요.
  - `vm_destroy`: 자기가 만든 VM만 지워요.
  - 권한이 없으면 `vm_id` 파라미터가 노출되지 않고, 모든 도구가 기본 VM에서 실행돼요.
- 도구 그룹: `shell`(bash), `files`(read/write/edit/glob/grep), `browser`, `desktop`(computer), `mcp`.
- 실행 경로: 웹 채팅, Task, cron 스케줄, 웹훅, 외부 API(API 키). 모두 "세션 + 작업 큐"라는 같은 경로로 처리돼요.
- 권한 구조:
  - 조직 owner/admin은 조직 전체를 관리해요.
  - 팀 maintainer는 팀 리소스를 관리해요.
  - member는 사용과 조회를 하고, 자기가 만든 리소스를 관리해요.
  - 노드는 시스템 관리자(첫 가입자)만 관리해요.

## 이미지 (GHCR)

| 이미지 | 태그 | 내용 |
|---|---|---|
| `ghcr.io/pixelzx0/genesis-x` | `latest`, `<버전>` | 컨트롤 플레인(`gx-server`, 패널 내장) + 노드 데몬(`gx-node`) |
| `ghcr.io/pixelzx0/genesis-x-vm` | `server` | VM 이미지: 셸·개발 도구·**헤드리스 Chromium**. bash/파일/브라우저 도구 |
| `ghcr.io/pixelzx0/genesis-x-vm` | `desktop` | `server` + Xfce 데스크톱·VNC·xdotool. computer 도구와 패널의 Desktop 화면 |

모두 `linux/amd64`와 `linux/arm64`로 빌드해요. `main`에 푸시하면 `.github/workflows/images.yml`이 커밋 태그(`sha-<커밋>`, `server-sha-<커밋>`, `desktop-sha-<커밋>`)로만 배포해요. `latest`, `server`, `desktop`과 버전 태그(`1.2.3`, `server-1.2.3`, `desktop-1.2.3`)는 `v*` 태그를 붙여 릴리즈할 때만 갱신돼요.
노드는 VM을 처음 만들 때 이미지를 자동으로 pull해요.

## 빠르게 실행하기 (Docker)

```bash
docker compose -f deploy/docker-compose.yml up -d postgres server
```

1. http://localhost:8080 에서 가입해요. 첫 계정이 시스템 관리자가 돼요.
2. **Admin › Nodes › Add node**에서 조인 토큰을 받아요.
3. 토큰을 `deploy/.env`에 `GX_NODE_TOKEN=...`으로 넣고 `docker compose -f deploy/docker-compose.yml up -d node`를 실행해요.
4. **Providers**에서 모델 제공자를 등록해요([모델 제공자](#모델-제공자)). 키 없이 시험하려면 `Echo`를 등록해요.
5. **Agents › New agent** → **Chat**.

다른 호스트를 노드로 추가할 때는 패널이 보여 주는 명령 중 하나를 실행해요.
```bash
docker network create gx-net 2>/dev/null; docker run -d --name gx-node --restart unless-stopped --network gx-net \
  -v /var/run/docker.sock:/var/run/docker.sock -v gx-node:/var/lib/genesis-x/node \
  -e GX_SERVER=https://genesis.example.com -e GX_NODE_TOKEN=gxn_… -e GX_NODE_NAME=seoul-a1 \
  ghcr.io/pixelzx0/genesis-x:latest gx-node
```

VM 이미지를 직접 빌드할 수도 있어요.
```bash
docker build -f images/vm/Dockerfile --target server  -t ghcr.io/pixelzx0/genesis-x-vm:server  .
docker build -f images/vm/Dockerfile --target desktop -t ghcr.io/pixelzx0/genesis-x-vm:desktop .
```
직접 만든 이미지를 쓰려면 이미지 안에서 `gx-vm`가 `0.0.0.0:7070`으로 떠 있어야 해요(`GX_VM_TOKEN`은 노드가 넣어 줘요). `FROM ghcr.io/pixelzx0/genesis-x-vm:server`에서 시작하는 게 가장 쉬워요.

## 개발 환경

```bash
# PostgreSQL이 필요해요(기본값: 로컬 소켓 postgres:///genesis_x)
cargo run -p gx-server                       # :8080, 시작할 때 마이그레이션 실행
cd web && npm install && npm run dev         # :5173, /api는 :8080으로 프록시
# Docker가 없는 머신: VM을 격리 없는 로컬 프로세스로 띄워요(개발 전용)
cargo build -p gx-vm
cargo run -p gx-node -- --server http://127.0.0.1:8080 --token gxn_… --provider local --data-dir ./data/node
```

`Echo` 프로바이더로 모델 없이 전체 경로를 확인할 수 있어요. `run: uname -a` 같은 메시지를 보내면 bash 도구 호출로 바뀌어 VM에서 실행돼요.

테스트와 린트:
```bash
cargo test --workspace && cargo clippy --workspace --all-targets && (cd web && npm run build)
```

## 설정 (gx-server)

| 환경 변수 | 기본값 | 설명 |
|---|---|---|
| `GX_DATABASE_URL` | `postgres:///genesis_x?host=/var/run/postgresql` | PostgreSQL |
| `GX_BIND` | `0.0.0.0:8080` | 리슨 주소 |
| `GX_PUBLIC_URL` | `http://localhost:8080` | 외부에서 보이는 URL. 노드 명령, 웹훅 URL, Origin 검사에 써요. `https://`이면 쿠키에 `Secure`가 붙어요 |
| `GX_MASTER_KEY` | 없음 | 저장된 비밀(API 키, MCP env)을 암호화하는 32바이트 base64 키. 없으면 `GX_DATA_DIR/master.key`를 만들어 써요 |
| `GX_DATA_DIR` | `./data` | 키 파일 위치 |
| `GX_ALLOW_SIGNUP` | `true` | `false`면 첫 계정 이후 가입이 막혀요 |
| `GX_DEFAULT_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:server` | 기본 VM 이미지(헤드리스) |
| `GX_DESKTOP_IMAGE` | `ghcr.io/pixelzx0/genesis-x-vm:desktop` | 데스크톱 VM 이미지 |
| `GX_NODE_IMAGE` | `ghcr.io/pixelzx0/genesis-x:latest` | 노드 추가 화면의 `docker run` 명령에 쓰는 이미지 |
| `GX_WORKERS` | `32` | 동시에 실행하는 에이전트 수 |

## 모델 제공자

**Providers › Add provider**에서 고르고, 키나 자격 증명은 암호화해서 저장해요. 모델 목록을 비워 두면 제공자에게 목록을 물어 저장해요(60개 이하일 때). 목록이 길면 에이전트에서 모델 ID를 직접 입력해요.

| 종류 | `kind` | 비밀 값 | 비고 |
|---|---|---|---|
| Anthropic | `anthropic` | API 키 | 프롬프트 캐싱, effort |
| Google Gemini | `gemini` | AI Studio API 키 | effort → thinking level |
| ChatGPT (Codex) | `chatgpt_codex` | 패널에서 ChatGPT 로그인(기기 코드), 또는 `~/.codex/auth.json` 붙여넣기 | ChatGPT 요금제로 Codex 백엔드(Responses API)를 써요. 토큰은 서버가 갱신해요 |
| Vertex AI | `vertex` | 서비스 계정 키 JSON(또는 Gemini 전용 express API 키) | 리전(기본 `global`). `claude-*`는 Anthropic on Vertex로 보내요 |
| Amazon Bedrock | `bedrock` | Bedrock API 키 또는 `ACCESS_KEY_ID:SECRET[:SESSION_TOKEN]` | 리전(기본 `us-east-1`). Converse API, SigV4 |
| OpenRouter | `openrouter` | API 키 | Chat Completions |
| OpenCode Zen | `opencode_zen` | API 키 | 모델별 라우팅: `claude-*` → Messages, `gpt-*` → Responses, `gemini-*` → generateContent, 나머지 → Chat Completions |
| OpenCode Go | `opencode_go` | API 키 | Zen과 같은 라우팅, 세션마다 `x-opencode-session` 헤더 |
| OpenScale | `openscale` | API 키 | `claude-*` → Messages, 나머지 → Chat Completions |
| OrcaRouter | `orcarouter` | API 키 | Chat Completions(`orcarouter/auto` 지원) |
| CrowLLM | `crowllm` | API 키 | `claude-*` → Messages, 나머지 → Chat Completions |
| Experiential | `experiential` | API 키 | `claude-*` → Messages, 나머지 → Chat Completions |
| OpenAI 호환 | `openai_compat` | API 키(선택) | Base URL 필수(vLLM, Ollama 등) |
| Echo | `echo` | 없음 | 오프라인 테스트 |

게이트웨이와 Anthropic은 **Custom endpoint**로 기본 주소를 바꿀 수 있어요(예: 직접 띄운 OrcaRouter Lite).

## 외부 API

```bash
# 패널 › API Keys에서 키를 발급해요(scope: run)
curl -X POST $GX/api/agents/$AGENT/tasks -H "Authorization: Bearer $KEY" \
     -H 'content-type: application/json' -d '{"prompt":"어제 에러 로그 요약해줘"}'
# → {"session_id": "...", "status": "queued"}
curl $GX/api/sessions/$SESSION -H "Authorization: Bearer $KEY"   # status, result, messages
```

웹훅은 `POST /hooks/{id}`에 `X-GX-Secret` 헤더를 붙여 호출해요. 프롬프트 템플릿에서 `{{body}}`와 `{{body.a.b}}`를 쓸 수 있어요.
실시간 이벤트는 `GET /api/sessions/{id}/events`(WebSocket)로 받아요.

## 현재 한계

- 컨트롤 플레인은 **단일 인스턴스**를 전제로 해요. 작업 큐는 Postgres라 여러 대로 늘릴 수 있지만, 노드 연결과 이벤트 버스가 프로세스 메모리에 있어요.
- VM 프로바이더는 컨테이너(docker/podman)뿐이에요. Firecracker/QEMU는 `VmProvider` trait로 추가하면 돼요.
- `local` 프로바이더는 격리가 없어서 개발용으로만 써야 해요.
- `chatgpt_codex`는 공개 API가 아니라 Codex 클라이언트가 쓰는 백엔드예요. 예고 없이 바뀔 수 있고, 사용 조건은 OpenAI 약관을 따라요.
