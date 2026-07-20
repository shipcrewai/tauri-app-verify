# Docker packaging for tauri-app-verify

This directory contains the Docker image and Compose stack for running the `tauri-app-verify` MCP server standalone with LiteLLM and Ollama.

## Files

- `Dockerfile` — multi-stage image that compiles the Rust MCP server.
- `entrypoint.sh` — selects the MCP transport (`stdio` or `sse`) and starts the server.
- `../litellm-config.yaml` — LiteLLM proxy configuration (managed by the LLM client unit).
- `../compose.yml` — Compose stack defining `tauri-app-verify`, `litellm`, and `ollama`.

## Build

From the repository root:

```bash
docker build -t tauri-app-verify:latest .
```

## Run

### Standalone container (stdio)

```bash
docker run --rm -e TRANSPORT=stdio tauri-app-verify:latest
```

### Standalone container (SSE)

```bash
docker run --rm -p 3000:3000 -e TRANSPORT=sse -e HOST=0.0.0.0 tauri-app-verify:latest
```

### Full Compose stack

```bash
docker compose up --build
```

The MCP server is exposed on port `3000` (configurable via `PORT`), LiteLLM on `4000`, and Ollama on `11434`.

## Environment variables

| Variable | Default | Description |
|----------|---------|-------------|
| `TRANSPORT` | `sse` | MCP transport: `stdio` or `sse`. |
| `PORT` | `3000` | Port for the SSE server. |
| `HOST` | `0.0.0.0` | Bind address for the SSE server. |
| `ALLOW_REMOTE` | `true` | Allow non-loopback connections in SSE mode. |
| `LITELLM_URL` | `http://litellm:4000` | URL of the LiteLLM proxy. |
| `OLLAMA_URL` | `http://ollama:11434` | URL of the Ollama service. |
