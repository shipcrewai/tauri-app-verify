---
title: "feat: tauri-app-verify MCP server and verification harness"
type: feat
date: 2026-07-19
deepened: 2026-07-19
origin: tauri-app-verify-plan.md
---

# feat: tauri-app-verify MCP server and verification harness

## Summary

Build a standalone MCP server that lets autonomous coding agents verify their own UI changes in Tauri v2 applications. The server supports two verification modes: autonomous deterministic builds (Mode A) and live attachment to a running dev server (Mode B). It captures screenshots and DOM evidence from the macOS native webview (WKWebView), routes vision models through a LiteLLM proxy with local-first Ollama and cloud fallback, and emits structured machine-readable reports. Linux and Windows capture are deferred to follow-up work.

---

## Problem Frame

Autonomous agents can generate code for Tauri apps, but they cannot reliably verify that the rendered desktop UI matches intent. Browser-based tools are insufficient because Tauri v2 runs inside the native macOS webview (WKWebView). Linux and Windows webview support is deferred. Human review is currently the only way to catch visual regressions, layout misalignments, and broken interactions. A generic, client-agnostic verification harness is needed so agents can self-verify before requesting human review, and humans can validate the agent's assessment rather than raw screenshots.

---

## Requirements

- R1. **macOS Tauri v2 support.** Works with any macOS Tauri v2 project regardless of frontend framework or styling approach. Linux and Windows support are deferred to follow-up work.
- R2. **Client-agnostic MCP server.** Exposes tools through the Model Context Protocol so Cursor, Claude Desktop, and oh-my-pi can consume it without client-specific code.
- R3. **Autonomous mode (Mode A).** Performs an isolated, deterministic build from scratch in a clean workspace and runs the full verification lifecycle without human intervention.
- R4. **Live mode (Mode B).** Attaches to a running Tauri dev server, uses the current session workspace, and runs incremental verification as the human codes.
- R5. **Local-first vision routing.** Uses a local Ollama vision model by default and falls back to a cloud provider only on timeout or low confidence. A `no_cloud` configuration flag must be available to disable cloud fallback entirely and prevent screenshots/DOM from leaving the local machine.
- R6. **Structured JSON output.** Emits machine-readable reports with assessment status, confidence, per-check findings, and raw evidence for agent self-correction.
- R7. **AI self-verify with confidence tiers.** High confidence (>0.9) auto-commits and notifies; medium (0.7–0.9) presents for human validation; low (<0.7) flags for human with raw evidence.
- R8. **Human validation workflow.** Supports approve, apply fix, reject, and comment actions on the AI assessment. Validation state is persisted with timestamps, actor identity, and associated assessment IDs so agents can resume reviews and maintain an audit trail.
- R9. **Baseline capture and diff.** Saves a baseline state and compares future verification runs against it.
- R10. **Docker packaging.** Ships as a container with optional LiteLLM and Ollama services for standalone use.

---

## Key Technical Decisions

- KTD1. **Core implementation in Rust.** Python has a stronger MCP and LLM integration ecosystem, but the project's hardest problem is native webview capture and deterministic Tauri builds. Rust provides direct access to the WKWebView API and matches the origin doc's repo structure. Linux and Windows capture will be added later. A Python core would still require a native capture module, adding inter-language complexity.
- KTD2. **Official `rmcp` SDK for the MCP server.** Use the `modelcontextprotocol/rust-sdk` (`rmcp` crate) rather than third-party alternatives because it is the official implementation, supports stdio and streamable HTTP transports, and provides macro-driven tool definitions.
- KTD3. **Dual transport: stdio and SSE.** Support stdio for Claude Desktop local spawning and SSE for Cursor/oh-my-pi remote connections. Transport is selected at startup via a flag or environment variable. The SSE transport binds to localhost by default and requires bearer-token or mTLS authentication; a separate flag or environment variable is required to expose it beyond the loopback interface.
- KTD4. **macOS capture strategy.** On macOS, the server starts the target app with the `webkit.developerExtras` preference enabled, connects to the Safari remote inspector over WebKit's remote-debugging protocol for DOM and styles, and uses `WKWebView.takeSnapshot` or `ScreenCaptureKit` for screenshots. CDP-based capture for Windows and Linux is deferred to follow-up work.
- KTD5. **LiteLLM proxy for model routing.** Run a LiteLLM proxy inside the container to handle model groups, retries, timeouts, and fallbacks. The Rust client calls the proxy with OpenAI-compatible requests rather than managing Ollama and cloud credentials separately.
- KTD6. **Deterministic builds via pinned Rust toolchain and locked Cargo.lock.** Mode A clones the target repo into an isolated workspace, installs the toolchain specified by `rust-toolchain.toml`, and builds with the committed `Cargo.lock`. Node frontend dependencies are locked with the package manager's lockfile (`package-lock.json`, `yarn.lock`, `pnpm-lock.yaml`).

---

## High-Level Technical Design

```mermaid
flowchart TB
    subgraph clients["MCP Clients"]
        C1[Cursor]
        C2[Claude Desktop]
        C3[oh-my-pi]
    end

    subgraph server["tauri-app-verify"]
        MCP[MCP Server rmcp]
        T[Tools]
        CAP[Capture Engine]
        LLM[LLM Client]
        REP[Report Formatter]
        BLD[Build Orchestrator]
    end

    subgraph llm_infra["LLM Infrastructure"]
        LIT[LiteLLM Proxy]
        OLL[Ollama]
        CLD[Cloud Provider]
    end

    subgraph target["Target Tauri App"]
        DEV[Live Dev Server]
        ISO[Isolated Build]
    end

    C1 -->|SSE| MCP
    C2 -->|stdio| MCP
    C3 -->|SSE| MCP
    MCP --> T
    T --> CAP
    T --> BLD
    T --> LLM
    CAP --> DEV
    BLD --> ISO
    LLM --> LIT
    LIT --> OLL
    LIT -->|fallback| CLD
    T --> REP
    REP --> clients
```

### Verification flow

1. The agent calls a tool (`verify_autonomous`, `verify_live`, `self_verify`, or `capture_baseline`).
2. The tool prepares the target state: Mode A builds in an isolated workspace; Mode B discovers and attaches to the running dev server.
3. The capture engine takes a screenshot and extracts DOM/computed styles.
4. The LLM client sends the screenshot and task context to the LiteLLM proxy.
5. The proxy routes to the local Ollama vision model first; if it fails or confidence is low, it falls back to a cloud model.
6. The tool parses the LLM response into the structured report schema.
7. If confidence is high, the tool returns a pass recommendation; if medium or low, it formats the assessment for human validation.
8. The human validates, and the agent iterates or ships.

---

## System-Wide Impact

- **Cross-platform surface.** The capture engine targets the macOS WKWebView engine in Phase 1. The backend is isolated behind a trait, and the orchestration layer assumes a unified `CaptureResult` shape so that Windows and Linux backends can be added later without changing downstream consumers (LLM prompts, report schema, diff engine).
- **Client parity.** The same MCP tools are consumed by Cursor (SSE), Claude Desktop (stdio), and oh-my-pi (SSE). Tool signatures and error shapes must be transport-agnostic. Adding a new tool requires updating all three client examples.
- **Data flow across trust boundaries.** Screenshots, DOM trees, and computed styles leave the user's local machine when the cloud fallback is triggered. The default local-first routing keeps most data on-device, but fallback configuration determines whether sensitive UI state can reach a cloud provider.
- **Determinism vs. iteration speed.** Mode A trades build speed for reproducibility; Mode B trades isolation for speed. The `verify_autonomous` tool must not accidentally use the developer's working directory, and the `verify_live` tool must not accidentally leak into a CI workspace.
- **External service lifecycle.** The MCP server depends on LiteLLM and Ollama in standalone mode. If either service is unhealthy, tool calls fail unless BYO-LLM mode is configured. The Docker compose setup is the primary way to ensure these services are co-located and discoverable.

---

## Scope Boundaries

### In scope

- Phase 1 Core Service: MCP server, capture engine, LLM client, self-verify/human-format tools, live mode, structured report schema.
- Phase 2 Build Orchestration: Docker packaging, autonomous mode, baseline capture and diff.
- Phase 3 Client Integration: Cursor auto-trigger config, Claude Desktop config, oh-my-pi skill definition.

### Deferred to follow-up work

- Phase 4 Ecosystem: GitHub Action, VS Code extension, public documentation site, open-source release.
- Cross-platform capture: Windows (WebView2) and Linux (WebKitGTK) webview capture.
- Advanced platform features: Windows accessibility APIs, iOS/Android verification, multi-monitor capture.
- Human review UI: a web dashboard for comparing screenshots and assessments.
- Hosting decision: which GitHub org or account owns the repo.

### Outside this product's identity

- General web-app testing (not Tauri-specific).
- Headless browser testing (e.g., Playwright against Chromium directly) without a Tauri webview.
- Linting or static code analysis.
- Non-vision verification (e.g., unit tests, API tests) unless they are part of the autonomous build pipeline.

---

## Implementation Units

### U1. Project scaffold and MCP server

- **Goal:** Create the Rust project, wire the official `rmcp` SDK, and expose the MCP server over stdio and SSE.
- **Requirements:** R2.
- **Dependencies:** None.
- **Files:** `Cargo.toml`, `src/main.rs`, `src/mcp/server.rs`, `src/mcp/tools.rs`, `src/mcp/transport.rs`, `mcp-tools.json`.
- **Approach:** Define tool names and JSON schemas using `rmcp` macros. Start the server with either a `tokio::io::stdin/stdout` transport or a `tokio::net`/`hyper` SSE transport based on a startup flag (`--transport stdio|sse`). The SSE transport must bind to localhost by default and authenticate remote clients with a bearer token or mTLS; binding to a non-localhost address requires an explicit opt-in flag. Register all tools up front even if their implementation is stubbed.
- **Patterns to follow:** The official `rmcp` examples (`examples/servers/src/counter_stdio.rs`) for server lifecycle and tool registration.
- **Test scenarios:**
  - Server starts in stdio mode and responds to `initialize`.
  - Server starts in SSE mode and exposes `/mcp/sse`.
  - `list_tools` returns all nine tool definitions with correct schemas.
  - Calling an unknown tool returns a clean MCP error.
- **Tools:** The MCP server exposes nine tools: `verify_autonomous`, `verify_live`, `self_verify`, `capture_baseline`, `approve_assessment`, `apply_assessment_fix`, `reject_assessment`, `add_assessment_comment`, and `health/ping`.
- **Verification:** A local test client can list tools and invoke a ping/health tool over both transports.

### U2. Hybrid capture engine

- **Goal:** Capture screenshots and structured DOM/styles from a Tauri v2 webview on macOS.
- **Requirements:** R1, R4, R6.
- **Dependencies:** U1.
- **Files:** `src/capture/mod.rs`, `src/capture/webkit.rs` (macOS).
- **Approach:** Use a platform trait (`CaptureBackend`) with a single macOS implementation. On macOS, use `objc` bindings to `WKWebView.takeSnapshot` or `ScreenCaptureKit` plus Safari remote inspector for DOM. The capture result includes a PNG screenshot, a serialized DOM tree, and a map of computed styles for relevant elements. Windows and Linux backends are deferred to follow-up work.
- **Patterns to follow:** Tauri v2 debug inspector documentation for the Safari remote-debugging flags.
- **Test scenarios:**
  - Capture a simple Tauri app on macOS and verify the screenshot is a non-empty PNG.
  - DOM tree contains the expected element selectors.
  - Computed styles include values for at least one targeted element.
  - Capture gracefully fails with a macOS-specific error when the webview is not reachable.
- **Verification:** A sample Tauri app in `fixtures/sample-tauri-app/` can be captured on the current platform.

### U3. LLM client and routing

- **Goal:** Build a client that calls the LiteLLM proxy with vision prompts and handles fallback/timeout.
- **Requirements:** R5, R6.
- **Dependencies:** U1.
- **Files:** `src/llm/client.rs`, `src/llm/routing.rs`, `src/llm/vision_prompt.rs`, `litellm-config.yaml`.
- **Approach:** Use `reqwest` with JSON payloads matching the OpenAI vision chat format. The prompt includes a base64-encoded screenshot, a task description, and optional DOM/style hints. Configuration provides the proxy URL, primary model (`ollama/llama3.2-vision`), timeout, retry count, and a `no_cloud` flag that disables cloud fallback entirely. Fallbacks are handled by the LiteLLM proxy; the Rust client only needs a timeout and retry policy. The client inspects the response for refusal or low-confidence markers and surfaces them to the caller.
- **Patterns to follow:** LiteLLM proxy fallbacks and `ollama_chat` provider configuration.
- **Test scenarios:**
  - Construct a prompt that includes a base64 screenshot and task description.
  - Timeout triggers fallback to the cloud model.
  - Malformed LLM response returns a structured error.
  - Retry happens on transient HTTP failures.
- **Verification:** Mock LiteLLM server responds to completion requests with predictable success/failure/fallback behavior.

### U4. self_verify and present_for_human tools

- **Goal:** Implement the core AI assessment tool and the human-facing report tool.
- **Requirements:** R6, R7, R8.
- **Dependencies:** U2, U3.
- **Files:** `src/verify/self_verify.rs`, `src/verify/human_format.rs`, `src/report/structured.rs`, `src/report/human.rs`.
- **Approach:** `self_verify` orchestrates capture, prompt construction, LLM invocation, and parsing of the structured response. The LLM is asked to return JSON matching the `ai_assessment` schema. `present_for_human` converts the assessment into Markdown with embedded screenshots, checklists, and proposed fixes. Confidence thresholds are configurable; the default tiers are >0.9 high, 0.7–0.9 medium, <0.7 low.
- **Patterns to follow:** Strongly typed serde structs for the report schema; thiserror for error categorization.
- **Test scenarios:**
  - Happy path: LLM returns a pass assessment with high confidence; tool reports status `pass`.
  - Medium confidence: tool returns `needs_review` and a human-formatted report.
  - Low confidence: tool returns `fail` with raw evidence.
  - LLM returns invalid JSON: tool returns a parse error with raw evidence attached.
  - Human format renders screenshots and per-check findings in Markdown.
- **Verification:** A mock LLM and mock capture produce the expected report status for each scenario.

### U5. verify_live (Mode B)

- **Goal:** Attach to a running Tauri dev server and verify the current UI state.
- **Requirements:** R4, R7.
- **Dependencies:** U2, U4.
- **Files:** `src/live/discover.rs`, `src/live/attach.rs`, `src/live/watch.rs`, `src/tools/verify_live.rs`.
- **Approach:** Discover the running Tauri app by locating the Safari Remote Inspector URL. The target app must be launched with the `webkit.developerExtras` preference enabled. Attach via the Safari remote-debugging protocol. Capture the current state and run `self_verify`. Optional `watch_changes` subscribes to DOM mutations via `MutationObserver` (injected through the inspector) and debounces verification. Windows and Linux live-mode support are deferred.
- **Patterns to follow:** Tauri dev server documentation for default ports on macOS; Safari remote inspector `Runtime.evaluate` for injecting JS observers.
- **Test scenarios:**
  - Discover a running Tauri dev app and attach successfully.
  - Run `verify_live` against the app and produce a structured report.
  - `watch_changes` emits a notification after a DOM change and debounces.
  - Attach fails gracefully when no dev server is running.
- **Verification:** A sample Tauri app is launched with `npm run tauri dev`, then `verify_live` returns a non-error report.

### U6. Structured report schema and validation

- **Goal:** Define the canonical JSON report format and validate all outputs against it.
- **Requirements:** R6, R7.
- **Dependencies:** U4.
- **Files:** `src/report/structured.rs`, `tests/report_schema_test.rs`, `schemas/report.json`.
- **Approach:** Define Rust structs for `VerifyReport`, `AiAssessment`, `Check`, and `HumanValidation`. Serialize with serde_json. Provide a JSON Schema file in `schemas/report.json` for external validation. Add unit tests that serialize known-good and known-bad reports and assert validation results.
- **Patterns to follow:** `schemars` for deriving JSON Schema from Rust types.
- **Test scenarios:**
  - A complete report serializes without field loss and validates against the schema.
  - A report with missing required fields fails validation.
  - Confidence values are bounded to [0, 1].
  - Enum fields (`pass`, `needs_review`, `fail`) reject invalid strings.
- **Verification:** JSON Schema tests pass and the schema matches the origin document's example.

### U7. Docker packaging and compose

- **Goal:** Build a container image that can run the MCP server standalone with optional LiteLLM and Ollama services.
- **Requirements:** R10.
- **Dependencies:** U1.
- **Files:** `Dockerfile`, `docker/entrypoint.sh`, `compose.yml`, `README.md`.
- **Approach:** Multi-stage Dockerfile: compile the Rust server in a builder image with Tauri system dependencies, then copy the binary into a runtime image. `compose.yml` defines services for `tauri-app-verify`, `litellm`, and `ollama`, with the required environment variables and port mapping. The Mode A build service runs with no outbound network access (or an explicit package-registry allowlist), a non-root user, and read-only source mounts. The entrypoint script selects the transport and starts the server.
- **Patterns to follow:** Tauri Docker build guides for Linux dependencies (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, etc.).
- **Test scenarios:**
  - Docker image builds successfully.
  - `docker compose up` brings up the MCP server and LiteLLM proxy.
  - Health endpoint on the MCP server responds from inside the container.
  - BYO-LLM mode runs with externally supplied `LITELLM_URL` and `OLLAMA_URL`.
- **Verification:** A CI-style build of the Dockerfile succeeds on the current platform.
- **Note:** The Docker image is Linux-based. It is used to run the MCP server, LiteLLM proxy, and Ollama services in standalone mode. Webview capture is not performed inside the container; capture runs on the macOS host. Windows and Linux webview capture are deferred. Local Ollama vision models require documented minimum resources (e.g., GPU memory or CPU fallback behavior) for reliable operation.

### U8. verify_autonomous (Mode A)

- **Goal:** Clone a target repo into an isolated workspace, build it deterministically, and run verification.
- **Requirements:** R3, R5, R7.
- **Dependencies:** U7, U4.
- **Files:** `src/build/isolate.rs`, `src/build/deterministic.rs`, `src/build/orchestrate.rs`, `src/tools/verify_autonomous.rs`.
- **Approach:** Accept a source URL or local path. Clone into a temp directory (or Docker volume). Detect the Tauri project structure (`src-tauri/Cargo.toml`, `tauri.conf.json`). Install the pinned Rust toolchain from `rust-toolchain.toml` or use a configured default. Install frontend dependencies from the package-manager lockfile and run the Tauri CLI build. Build with `cargo build` and the committed `Cargo.lock`. Launch the built binary, capture the UI, run `self_verify`, and clean up the workspace on completion or failure. The build step runs inside a sandboxed container with no network egress (or an explicit package-registry allowlist), a non-root user, and read-only source mounts.
- **Patterns to follow:** `cargo` deterministic build semantics; Tauri project layout conventions.
- **Test scenarios:**
  - Clone a sample Tauri repo and build it successfully in isolation.
  - Build fails when `Cargo.lock` is missing or the toolchain cannot be installed.
  - Verification runs after the app launches and before cleanup.
  - Workspace is cleaned up even when verification fails.
- **Verification:** A sample repo builds and verifies end-to-end in a clean container.

### U9. Baseline capture and diff

- **Goal:** Save a baseline state and compare future verification runs against it.
- **Requirements:** R9.
- **Dependencies:** U2, U4, U6.
- **Files:** `src/verify/diff.rs`, `src/tools/capture_baseline.rs`, `src/storage/baseline.rs`.
- **Approach:** `capture_baseline` captures screenshot, DOM, and styles and stores them under a baseline directory keyed by target repo and checkpoint name. The baseline directory is restricted to the owning user and supports a retention/TTL policy (e.g., default 30 days or an explicit prune command). On subsequent runs, `self_verify` loads the baseline and includes the diff context in the prompt. The `verify/diff` module computes image diff metrics and DOM drift summaries.
- **Patterns to follow:** Image diff libraries (e.g., `image` crate for pixel comparison); baseline storage as a directory of files rather than a database.
- **Test scenarios:**
  - Capture a baseline and verify it is stored and retrievable.
  - Compare a changed screenshot against the baseline and detect a non-zero diff.
  - Compare an identical screenshot and report zero diff.
  - Missing baseline returns an error with instructions to capture one.
- **Verification:** A baseline-diff workflow produces expected diff results for known changed and unchanged screenshots.

### U10. Cursor integration

- **Goal:** Provide Cursor configuration and rules so the agent can auto-trigger verification on relevant file saves.
- **Requirements:** R2.
- **Dependencies:** U4.
- **Files:** `examples/.cursor/mcp.json`, `examples/.cursor/rules.md`, `README.md`.
- **Approach:** Document the `.cursor/mcp.json` entry pointing at the SSE endpoint. Provide a sample Cursor rule that calls `self_verify` after saves matching `*.tsx`, `*.css`, `*.html`, etc. This is documentation and configuration; no server-side code is Cursor-specific.
- **Test expectation:** Validate the `.cursor/mcp.json` and `rules.md` files with a syntax check and a sample rule invocation; confirm the tool endpoint is reachable.

### U11. Claude Desktop integration

- **Goal:** Provide Claude Desktop configuration for local Docker-based spawning.
- **Requirements:** R2.
- **Dependencies:** U4.
- **Files:** `examples/claude_desktop_config.json`, `README.md`.
- **Approach:** Document the `claude_desktop_config.json` entry that spawns the Docker container with stdio transport. Note that Claude Desktop will ask permission before applying fixes, so the `present_for_human` tool is the primary integration point.
- **Test expectation:** Validate the `claude_desktop_config.json` entry with a syntax check and confirm the Docker container starts with stdio transport.

### U12. oh-my-pi skill definition

- **Goal:** Provide an oh-my-pi skill definition with mode triggers and routing config.
- **Requirements:** R2.
- **Dependencies:** U4, U5, U8.
- **Files:** `examples/tauri-app-verify.yaml`, `README.md`.
- **Approach:** Document the skill YAML with autonomous and live mode triggers, endpoint, model routing, and stage configuration. The server itself does not parse this YAML; the oh-my-pi client uses it to decide when to call which tool.
- **Test expectation:** Validate the skill YAML with a syntax check and confirm mode triggers and tool routing map to the documented tools.

---

## Risks & Dependencies

- **Native capture fragility.** macOS webview APIs and remote-inspector endpoints can change between OS updates. Risk is mitigated by isolating the backend behind a trait and adding macOS fixture tests. Windows and Linux capture are deferred, so their platform-specific risks are out of scope for Phase 1.
- **LLM output inconsistency.** Local vision models may produce inconsistent JSON or confidence scores. Risk is mitigated by strict schema validation, retry logic, and fallback to cloud models.
- **Deterministic build drift.** The target project's build environment may require system dependencies not captured in `Cargo.lock`. Risk is mitigated by documenting the requirement for a `Dockerfile` or `compose.yml` in the target repo and falling back to the host toolchain only when explicitly configured.
- **MCP transport compatibility.** Not all clients support the same transport. Risk is mitigated by supporting both stdio and SSE and documenting per-client configuration.
- **Privacy and data egress.** Screenshots may contain sensitive user data or proprietary UI. Local-first routing mitigates most of this, but cloud fallback configuration must be explicit and auditable. Consider supporting a `no_cloud` flag that disables fallback entirely.
- **External dependency on LiteLLM and Ollama.** The standalone stack requires these services. Risk is mitigated by the BYO-LLM mode and clear environment-variable configuration.
- **Supply-chain risk in target builds.** Mode A clones and executes the target repo's build scripts. Malicious or broken `build.rs` files in the target can affect the isolated workspace. Risk is mitigated by building inside a container and cleaning up the workspace after each run.

---

## Open Questions

- What is the default cloud fallback model and provider? The plan assumes OpenAI GPT-4o based on the origin doc, but credentials and provider choice are left to the operator. Resolve at deployment time.
- How should baseline storage be shared across agents or CI runs? The plan uses local filesystem storage; shared storage is deferred.
- What is the final hosting org or account for the public repo? This is a project-management decision outside the implementation scope.

---

### From 2026-07-19 document review

- R7 high-confidence auto-commit: The requirement says high-confidence assessments auto-commit, but the verification flow shows every tier returning to a human. Resolve whether to remove auto-commit or add strict opt-in safeguards.
- macOS capture feasibility: The plan describes in-process `WKWebView.takeSnapshot` or `ScreenCaptureKit` for macOS, but the MCP server cannot access the target app's WKWebView object and ScreenCaptureKit requires interactive permissions. Resolve the macOS capture architecture.
- Cross-platform capture: Windows (WebView2) and Linux (WebKitGTK) webview capture are deferred. When they are reintroduced, verify the correct inspector protocols and update KTD4/U2 accordingly.
- `self_verify` tool boundary: Clarify whether `self_verify` is an exposed MCP tool or an internal function used by `verify_autonomous` and `verify_live`.
- Mode selection triggers: Define when an agent or user should choose Mode A (autonomous build) versus Mode B (live dev attach).

## Sources & Research

- `tauri-app-verify-plan.md` — origin requirements and design document.
- `modelcontextprotocol/rust-sdk` — official Rust MCP SDK (`rmcp` crate). Stdio examples are the recommended pattern for Claude Desktop; SSE transport is supported for remote clients.
- `v2.tauri.app/develop` and `v2.tauri.app/reference/webview-versions` — Tauri v2 uses WKWebView on macOS. Platform-specific inspectors are required for DOM access.
- `chromedevtools.github.io/devtools-protocol` — CDP endpoint documentation for future Windows and Linux webview support.
- `docs.litellm.ai/docs/providers/ollama` and `docs.litellm.ai/docs/proxy/reliability` — LiteLLM Ollama provider and fallback configuration.
- `crates.io/crates/rust-mcp-sdk` and `crates.io/crates/mcp-protocol-sdk` — alternative Rust MCP SDKs considered; official `rmcp` selected for spec alignment and maintenance backing.
- `github.com/rust-mcp-stack/rust-mcp-sdk` — community alternative with async framework support; not selected because the official SDK is sufficient for this project.
