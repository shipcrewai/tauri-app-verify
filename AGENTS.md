# Repository Guidelines

## Project Overview

`tauri-app-verify` is a Rust-based MCP (Model Context Protocol) server that lets autonomous coding agents verify Tauri v2 application UI changes automatically. It captures real visual and structural evidence from a running Tauri app (PNG screenshots, DOM tree, computed styles) and assesses it using vision-capable LLMs, producing a deterministic, machine-readable report.

The server is client-agnostic: it can be driven by Claude Desktop, Cursor, or any other MCP host.

<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:6cd5cc61 -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` to see full workflow context and commands.

### Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work
bd close <id>         # Complete work
```

### Rules

- Use `bd` for ALL task tracking — do NOT use TodoWrite, TaskCreate, or markdown TODO lists
- Run `bd prime` for detailed command reference and session close protocol
- Use `bd remember` for persistent knowledge — do NOT use MEMORY.md files

**Architecture in one line:** issues live in a local Dolt DB; sync uses `refs/dolt/data` on your git remote; `.beads/issues.jsonl` is a passive export. See https://github.com/gastownhall/beads/blob/main/docs/SYNC_CONCEPTS.md for details and anti-patterns.

## Agent Context Profiles

The managed Beads block is task-tracking guidance, not permission to override repository, user, or orchestrator instructions.

- **Conservative (default)**: Use `bd` for task tracking. Do not run git commits, git pushes, or Dolt remote sync unless explicitly asked. At handoff, report changed files, validation, and suggested next commands.
- **Minimal**: Keep tool instruction files as pointers to `bd prime`; use the same conservative git policy unless active instructions say otherwise.
- **Team-maintainer**: Only when the repository explicitly opts in, agents may close beads, run quality gates, commit, and push as part of session close. A current "do not commit" or "do not push" instruction still wins.

## Session Completion

This protocol applies when ending a Beads implementation workflow. It is subordinate to explicit user, repository, and orchestrator instructions.

1. **File issues for remaining work** - Create beads for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **Handle git/sync by active profile**:
   ```bash
   # Conservative/minimal/default: report status and proposed commands; wait for approval.
   git status

   # Team-maintainer opt-in only, unless current instructions forbid it:
   git pull --rebase
   git push
   git status
   ```
5. **Hand off** - Summarize changes, validation, issue status, and any blocked sync/commit/push step

**Critical rules:**
- Explicit user or orchestrator instructions override this Beads block.
- Do not commit or push without clear authority from the active profile or the current user request.
- If a required sync or push is blocked, stop and report the exact command and error.
<!-- END BEADS INTEGRATION -->

## Architecture & Data Flow

The codebase follows a layered, async pipeline:

```mermaid
MCP Tool Request
  -> Tool Handler (src/tools/)
  -> SelfVerifyEngine (src/verify/self_verify.rs)
     -> Capture Backend (src/capture/webkit.rs on macOS)
     -> Optional Baseline Diff (src/storage/baseline.rs + src/verify/diff.rs)
     -> LLM Client (src/llm/client.rs) -> LiteLLM Proxy -> Ollama / OpenAI
  -> VerifyReport (src/report/structured.rs)
  -> Human Markdown or JSON Result
```

Operational modes:

- **Autonomous (`verify_autonomous`)**: clones the target repo into an isolated workspace, performs a deterministic build, launches the app, captures and verifies, then cleans up. Implemented via `src/build/orchestrate.rs`.
- **Live (`verify_live`)**: attaches to an already-running Tauri dev server via the Safari Remote Inspector, captures the current UI state, and verifies without a rebuild.
- **Self-verify (`self_verify`)**: core engine used by both modes; orchestrates capture, diff, LLM assessment, and report construction.

Dependency injection is trait-based and test-friendly:

- `CaptureBackend` trait isolates platform-specific capture logic (`src/capture/mod.rs`).
- `SelfVerifyEngine` accepts injected `CaptureBackend` and `LlmClient` configurations.
- Tool functions expose a test-friendly `*_with_*` variant (e.g., `verify_autonomous_with_orchestrator`, `verify_live_with_engine`) for unit and integration testing.

## Key Directories

| Directory | Purpose |
|-----------|---------|
| `src/` | Library and binary source code. |
| `src/main.rs` | CLI entry point; parses `TRANSPORT`, `PORT`, `HOST`, `ALLOW_REMOTE`; starts stdio or SSE MCP server. |
| `src/lib.rs` | Public module exports and shared types (`CaptureResult`, `BaselineConfig`). |
| `src/mcp/` | MCP server implementation (`server.rs`), tool definitions (`tools.rs`), and transport helpers (`transport.rs`). |
| `src/tools/` | High-level MCP tool implementations: `verify_autonomous`, `verify_live`, `capture_baseline`. |
| `src/build/` | Autonomous build pipeline: `isolate.rs`, `deterministic.rs`, `orchestrate.rs`. |
| `src/capture/` | Platform-specific UI capture. `webkit.rs` is the macOS backend; `mod.rs` defines the `CaptureBackend` trait. |
| `src/live/` | Live dev-server attach, discovery, watch, and capture via Safari Remote Inspector / WebSocket. |
| `src/llm/` | OpenAI-compatible LLM client, LiteLLM routing, and vision prompt construction. |
| `src/verify/` | Diff engine, self-verify engine, and human-format helpers. |
| `src/report/` | Structured report types (`structured.rs`) and Markdown rendering (`human.rs`). |
| `src/storage/` | Baseline storage and retrieval. |
| `tests/` | Integration tests. |
| `schemas/` | Committed JSON schema for `VerifyReport`. |
| `docker/` | `Dockerfile`, `entrypoint.sh`, and container notes. |
| `examples/` | Client configs for Claude Desktop, Cursor, and oh-my-pi skill definition. |

## Development Commands

```bash
# Build the release binary
make build

# Run the MCP server locally (stdio)
make run

# Run the MCP server with SSE transport on port 3000
make run-sse

# Run all tests
make test

# Format code
make fmt

# Run Clippy and format check
make lint

# CI-style gate: fmt + lint + tests
make check

# Build and install the binary into ~/.cargo/bin
make install

# Docker / Compose
make docker-build
make compose-up
make compose-down
make compose-logs

# Regenerate schemas/report.json from Rust types
UPDATE_SCHEMA=1 cargo test --test report_schema_test update_schema -- --ignored
```

## Code Conventions & Common Patterns

### Formatting & Naming

- Rust 2021 edition; standard `cargo fmt` formatting.
- Module directories use `mod.rs` files (`src/mcp/mod.rs`, `src/live/mod.rs`, etc.).
- Public error types use `Error` suffix (`SelfVerifyError`, `LiveError`, `LlmError`).
- Public engine types use a domain suffix (`SelfVerifyEngine`, `Orchestrator`, `LiveEvaluator`).
- Configuration structs use `Config` suffix and implement `Default` (`BaselineConfig`, `LlmConfig`, `AutonomousConfig`).
- Parameter structs for MCP tools live in `src/mcp/tools.rs` and mirror the JSON schema in `mcp-tools.json`.

### Error Handling

- Application-level errors use `thiserror` with `#[from]` conversions.
- Top-level async functions generally return `anyhow::Result<T>` for simple error propagation.
- Domain-specific functions return custom error enums so callers can distinguish failure modes:

  ```rust
  // src/live/error.rs
  #[derive(Debug, Error)]
  pub enum LiveError {
      #[error("no dev server found for {repo_key}: {message}")]
      NoDevServer { repo_key: String, message: String },
      #[error("inspector request failed: {0}")]
      InspectorRequest(#[from] reqwest::Error),
      // ...
  }
  ```

- `anyhow::bail!` is used in CLI/main for fatal configuration errors (e.g., unknown transport).

### Async & Concurrency

- The server is fully async using `tokio` with `features = ["full"]`.
- Top-level `#[tokio::main]` is in `src/main.rs`.
- Async tests use `#[tokio::test]`.
- Shared state uses `Arc` and trait objects (`Arc<dyn CaptureBackend + Send + Sync>`) rather than global state.
- WebSocket inspector communication uses `tokio-tungstenite`; HTTP SSE uses `axum`.

### Dependency Injection & State Management

- State is passed explicitly through constructors and function arguments; there is no global state.
- Engines are configured via constructor methods and then passed by reference into tool functions:

  ```rust
  // src/tools/verify_live.rs
  let engine = SelfVerifyEngine::default_for_baseline_config(baseline_config)?;
  verify_live_with_engine(params, &engine, inspector_url).await
  ```

- Tool implementations expose a test seam with a `*_with_engine` / `*_with_orchestrator` helper that accepts injected dependencies.
- LLM configuration is loaded from environment via `LlmConfig::from_env()` with sensible defaults.

### MCP Tool Patterns

- Tools are declared in `src/mcp/server.rs` using `rmcp` macros: `#[tool_router]`, `#[tool_handler]`, `#[tool(...)]`.
- Tool parameters are deserialized by `rmcp` into `VerifyAutonomousParams`, `VerifyLiveParams`, etc., defined in `src/mcp/tools.rs`.
- Server instructions in `#[tool_handler(...)]` summarize all exposed tools for the host.
- `mcp-tools.json` is the source-of-truth contract; unit tests verify it matches runtime tool definitions.

### JSON Schema & Reporting

- `VerifyReport` is defined in `src/report/structured.rs` and derives `serde::Serialize`, `serde::Deserialize`, and `schemars::JsonSchema`.
- `schemas/report.json` is the committed JSON schema and is checked in tests.
- Use `UPDATE_SCHEMA=1` to regenerate it when the Rust types change.
- Confidence maps to status tiers: `> 0.9` pass, `0.7–0.9` needs_review, `< 0.7` fail.

## Important Files

| File | Why it matters |
|------|----------------|
| `src/main.rs` | Binary entry point; transport setup and CLI args. |
| `src/lib.rs` | Public module tree and shared types. |
| `src/mcp/server.rs` | MCP tool router and handler implementation. |
| `src/mcp/tools.rs` | Tool parameter structs and helper builders. |
| `src/tools/verify_autonomous.rs` | Autonomous verification tool entry point. |
| `src/tools/verify_live.rs` | Live dev-server verification tool entry point. |
| `src/verify/self_verify.rs` | Core verification engine. |
| `src/build/orchestrate.rs` | Isolated build/launch/verify/cleanup orchestration. |
| `src/capture/webkit.rs` | macOS WebKit capture backend. |
| `src/llm/client.rs` | OpenAI-compatible LLM client. |
| `src/report/structured.rs` | Report types and schema derivation. |
| `src/storage/baseline.rs` | Baseline storage for diff comparisons. |
| `schemas/report.json` | Committed report schema. |
| `Cargo.toml` | Dependencies and feature flags. |
| `Makefile` | Standard development tasks. |
| `mcp-tools.json` | MCP tool definitions for clients. |
| `litellm-config.yaml` | LLM proxy routing (Ollama local-first, OpenAI fallback). |
| `compose.yml` | Full Docker stack: MCP server + LiteLLM + Ollama. |
| `examples/tauri-app-verify.yaml` | oh-my-pi skill definition example. |
| `CLAUDE.md` | Beads issue tracker rules and agent workflow. |

## Runtime/Tooling Preferences

- **Language**: Rust, edition 2021.
- **Package manager**: Cargo.
- **Async runtime**: Tokio (full feature set).
- **Transport**: Supports `stdio` (default for MCP hosts) and `SSE` (HTTP server mode).
- **Platform constraints**: Native capture requires macOS and the `objc` crate. Linux and Windows capture backends are stubbed for future extension. The Docker image installs Linux Tauri v2 build dependencies so autonomous builds can run on Linux even though capture is macOS-only today.
- **LLM stack**: LiteLLM proxy routes requests; default local model is `ollama/llama3.2-vision`, with cloud fallback configured in `litellm-config.yaml`.
- **Environment variables**:
  - `TRANSPORT=stdio|sse`
  - `PORT` (default `3000`)
  - `HOST` (default `127.0.0.1`; use `0.0.0.0` with `ALLOW_REMOTE=true`)
  - `LITELLM_URL` / `OLLAMA_URL` for LLM endpoints
  - `TAV_AUTH_TOKEN` for authenticated SSE access
- **Deployment**: standalone binary (`cargo install --path .`), Docker container, or embedded MCP server in Claude Desktop / Cursor.

## Testing & QA

- **Test runner**: `cargo test` (or `make test`).
- **Async tests**: use `#[tokio::test]`.
- **Integration tests**:
  - `tests/report_schema_test.rs`: validates `VerifyReport` serialization against `schemas/report.json`, checks business constraints (e.g., confidence bounds), and verifies type-to-schema parity.
  - `tests/baseline_diff_test.rs`: tests baseline capture and image/DOM diffing using synthetic 8x8 PNGs and isolated `tempfile` directories.
- **Unit tests**: modules contain inline `#[cfg(test)]` tests, including mock `CaptureBackend` and mock LLM handler tests in `src/mcp/server.rs`.
- **Quality gates**:
  - `make lint` runs `cargo clippy --all-targets --all-features -- -D warnings` and `cargo fmt --check`.
  - `make check` runs formatting, linting, and tests in sequence.
- **Schema updates**: when report types change, regenerate `schemas/report.json` with:
  ```bash
  UPDATE_SCHEMA=1 cargo test --test report_schema_test update_schema -- --ignored
  ```
- No coverage tooling is currently configured; rely on the existing integration tests and the `make check` gate.
