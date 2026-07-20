# tauri-app-verify

A standalone MCP server and verification harness for Tauri v2 apps. Enables autonomous coding agents to verify their own UI changes with deterministic builds, visual analysis, and structured failure output.

---

## Overview

`tauri-app-verify` is a generic tool that works with any Tauri v2 project. It is not tied to any specific app, framework, or AI client. It provides:

- **AI self-verification** — agents review their own UI changes before human review
- **Human-in-the-loop validation** — humans validate AI assessments, not raw UI
- **Two modes** — isolated deterministic builds (autonomous) or live dev server attach (assisted)
- **Vision model routing** — local Ollama first, cloud fallback via LiteLLM
- **Structured failure output** — machine-readable reports for agent self-correction

---

## Architecture

```
┌─────────────┐     ┌──────────────────┐     ┌──────────────┐     ┌──────────────┐
│   Agent      │────▶│  tauri-app-verify │────▶│  LiteLLM     │────▶│  Ollama      │
│  (Cursor/    │     │  (MCP server +    │     │  (router)     │     │  (local)      │
│   Claude/    │     │   WebKit capture) │     │              │     │              │
│   oh-my-pi)  │     │                  │     │              │────▶│  Cloud        │
└─────────────┘     └──────────────────┘     └──────────────┘     │  (fallback)   │
        │                    │                    │                 └──────────────┘
        │                    │                    │
        └────────────────────┴────────────────────┘
              (structured failure report)
```

---

## Modes

### Mode A: Autonomous (Humanless Loop)

- Isolated workspace per session
- Deterministic build from scratch
- Full verification lifecycle managed by agent
- Used in CI/CD or fully autonomous workflows

### Mode B: Live (Human-in-the-Loop)

- Attaches to running Tauri dev server
- Uses current session workspace
- Incremental verification as human codes
- AI self-verifies first, human validates AI's assessment

---

## Verification Flow

```
1. Agent writes code
2. AI self-verify (tauri-app-verify)
   ├─ High confidence (>0.9): Auto-commit, notify human
   ├─ Medium confidence (0.7-0.9): Present assessment for human validation
   └─ Low confidence (<0.7): Flag for human, present raw evidence
3. Human validates AI's assessment (approve / apply fix / reject / comment)
4. Iterate or ship
```

---

## MCP Tools

| Tool | Purpose | Who Calls |
|------|---------|-----------|
| `verify_autonomous` | Full isolated build + verify | Agent (Mode A) |
| `verify_live` | Attach to running app + verify | Agent (Mode B) |
| `self_verify` | AI-only structured assessment | Agent (internal) |
| `present_for_human` | Format AI assessment for human review | Agent (when uncertain) |
| `capture_baseline` | Save current state as comparison point | Agent or human |
| `watch_changes` | Subscribe to live DOM/render changes | Agent (Mode B) |

---

## Structured Output Schema

```json
{
  "id": "uuid",
  "mode": "autonomous | live",
  "stage": "ai_self_verify | human_validation | approved | rejected",

  "ai_assessment": {
    "status": "pass | needs_review | fail",
    "confidence": 0.72,
    "summary": "Login button is 10px lower than design spec",
    "checks": [
      {
        "type": "alignment",
        "status": "fail",
        "severity": "minor",
        "element": ".login-button",
        "expected": { "x": 100, "y": 200 },
        "actual": { "x": 100, "y": 210 },
        "proposed_fix": "margin-top: 20px → 10px"
      }
    ],
    "raw_evidence": {
      "screenshot": "base64:...",
      "dom_tree": "...",
      "computed_styles": "..."
    }
  },

  "human_validation": {
    "action": "approve | apply_fix | reject | comment",
    "comment": "...",
    "corrected_assessment": "..."
  }
}
```

---

## Repo Structure

```
tauri-app-verify/
├── Cargo.toml                    # Rust core
├── src/
│   ├── main.rs                   # MCP server + HTTP API
│   ├── mcp/                      # MCP protocol implementation
│   │   ├── server.rs
│   │   ├── tools.rs
│   │   └── transport.rs
│   ├── capture/                  # WebKit snapshot + CDP
│   │   ├── webkit.rs             # WKWebView.takeSnapshot
│   │   ├── cdp.rs                # Chrome DevTools Protocol
│   │   └── accessibility.rs      # macOS AX APIs
│   ├── verify/                   # Analysis pipeline
│   │   ├── self_verify.rs        # AI-only assessment
│   │   ├── human_format.rs       # Human-facing report
│   │   └── diff.rs               # Baseline comparison
│   ├── build/                    # Mode A orchestration
│   │   ├── isolate.rs            # Docker workspace setup
│   │   ├── deterministic.rs      # Pinned toolchain builds
│   │   └── orchestrate.rs        # Build + launch + capture
│   ├── live/                     # Mode B attach
│   │   ├── discover.rs           # Find running Tauri app
│   │   ├── attach.rs             # WebKit inspector connect
│   │   └── watch.rs              # MutationObserver + debounce
│   ├── llm/                      # LiteLLM client
│   │   ├── client.rs
│   │   ├── vision_prompt.rs
│   │   └── routing.rs            # Local → cloud fallback
│   └── report/                   # Output formatting
│       ├── structured.rs
│       └── human.rs
├── docker/
│   ├── Dockerfile
│   └── entrypoint.sh
├── compose.yml                   # Standalone compose
├── mcp-tools.json                # MCP tool definitions
├── litellm-config.yaml           # Example LiteLLM routing
└── README.md
```

---

## Client Integration

### Cursor

`.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "tauri-app-verify": {
      "url": "http://localhost:3001/mcp/sse"
    }
  }
}
```

Cursor auto-calls `self_verify` after file saves matching `*.tsx, *.css, *.html`.

### Claude Desktop

`claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "tauri-app-verify": {
      "command": "docker",
      "args": ["run", "--rm", "-p", "3001:3001", "tauri-app-verify:latest"]
    }
  }
}
```

Claude asks permission before applying fixes, explains reasoning in natural language.

### oh-my-pi

`~/.omp/skills/tauri-app-verify.yaml`:

```yaml
name: tauri_app_verify
endpoint: http://localhost:3001/mcp/sse

modes:
  autonomous:
    trigger: "verify.*pr|test.*full|autonomous.*check"
    workspace: isolated
    build: full

  live:
    trigger: "check.*ui|alignment|visual.*regression"
    workspace: current_session
    build: hmr_only
    auto_trigger: on_file_save

routing:
  vision_model: ollama/llama3.2-vision
  fallback: openai/gpt-4o
  timeout: 30s

stages:
  - name: ai_self_verify
    required: true
    human_visible: false
    auto_retry: 2

  - name: human_validation
    required: only_if_ai_uncertain
    condition: "ai_self_verify.confidence < 0.9"
    human_visible: true
```

---

## Deployment

### Standalone (includes LiteLLM + Ollama)

```bash
git clone https://github.com/covenant-gov/tauri-app-verify
cd tauri-app-verify
docker compose up
```

### Bring Your Own LLM

```bash
docker run -p 3001:3001   -e LITELLM_URL=http://host.docker.internal:4000   -e OLLAMA_URL=http://host.docker.internal:11434   tauri-app-verify:latest
```

---

## Phase Plan

### Phase 1: Core Service (MVP)

- [ ] MCP server scaffold (`@modelcontextprotocol/sdk` or Rust equivalent)
- [ ] WebKit snapshot capture (`WKWebView.takeSnapshot` via Rust `objc`)
- [ ] LiteLLM client for vision model routing
- [ ] `self_verify` + `present_for_human` tools
- [ ] `verify_live` Mode B implementation
- [ ] Structured JSON output schema

### Phase 2: Build Orchestration

- [ ] `verify_autonomous` Mode A implementation
- [ ] Docker workspace isolation
- [ ] Deterministic build pipeline (pinned Rust, locked deps)
- [ ] Baseline capture + comparison (`capture_baseline`)

### Phase 3: Client Polish

- [ ] Cursor auto-verify on file save
- [ ] Claude human-friendly report formatting
- [ ] oh-my-pi skill definition + tiered routing
- [ ] `watch_changes` live subscription (Mode B)

### Phase 4: Ecosystem

- [ ] GitHub Action for CI verification (Mode A only)
- [ ] VS Code extension (optional, MCP may suffice)
- [ ] Documentation + examples for non-Pacto projects
- [ ] Open source release (tauri-community or standalone)

---

## Key Principles

1. **Generic** — Works with any Tauri v2 app, any frontend framework
2. **Client-agnostic** — MCP standard, no lock-in to Cursor/Claude/oh-my-pi
3. **Local-first** — Ollama vision models by default, cloud only on timeout/low confidence
4. **AI self-verify first** — Human validates AI's assessment, not raw UI
5. **Deterministic** — Mode A builds are reproducible; Mode B is fast but less strict
6. **Structured output** — Machine-readable reports enable agent self-correction

---

## Open Questions

1. **Rust vs TypeScript core** — Rust for WebKit native access, or TypeScript with `node-mac-permissions`?
2. **CDP vs SCK** — Chrome DevTools Protocol for structured DOM, or ScreenCaptureKit for zero Tauri changes?
3. **Vision model** — Llama 3.2 Vision, Qwen2-VL, or Moondream for local fast checks?
4. **Hosting** — `tauri-apps` org, `covenant-gov`, or personal repo?

---

*Created for Issue #47: Enable autonomous coding agents to verify their own code changes against the real Tauri desktop app, with deterministic filesystem isolation and structured failure output.*
