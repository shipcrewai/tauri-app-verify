# Makefile for tauri-app-verify
# Default target shows available commands.

.PHONY: help build test run run-sse lint fmt check clean install docker-build docker-run compose-up compose-down

.DEFAULT_GOAL := help

# ---------------------------------------------------------------------------
# Cargo / Rust lifecycle
# ---------------------------------------------------------------------------

help: ## Show this help message
	@echo "Usage: make <target>"
	@echo ""
	@echo "Available targets:"
	@grep -E '^[a-zA-Z0-9_-]+:.*?## .*$$' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*?## "}; {printf "  %-18s %s\n", $$1, $$2}'

build: ## Build the Rust binary in release mode
	cargo build --release

test: ## Run all Rust tests
	cargo test

run: ## Run the MCP server locally with stdio transport
	cargo run -- --transport stdio

run-sse: ## Run the MCP server locally with SSE transport on port 3000
	cargo run -- --transport sse --port 3000 --allow-remote

# ---------------------------------------------------------------------------
# Quality / maintenance
# ---------------------------------------------------------------------------

lint: ## Run Clippy and format check
	cargo clippy --all-targets --all-features -- -D warnings
	cargo fmt --check

fmt: ## Format Rust code with rustfmt
	cargo fmt

check: fmt lint test ## Run fmt, lint, and tests (CI-style gate)

# ---------------------------------------------------------------------------
# Docker / Compose lifecycle
# ---------------------------------------------------------------------------

docker-build: ## Build the Docker image
	docker build -t tauri-app-verify:latest .

docker-run: ## Run the Docker container in stdio mode
	docker run --rm -e TRANSPORT=stdio tauri-app-verify:latest

docker-run-sse: ## Run the Docker container in SSE mode on port 3000
	docker run --rm -p 3000:3000 -e TRANSPORT=sse -e HOST=0.0.0.0 tauri-app-verify:latest

compose-up: ## Start the full Docker Compose stack (MCP + LiteLLM + Ollama)
	docker compose up --build -d

compose-down: ## Stop and remove the Docker Compose stack
	docker compose down

compose-logs: ## Follow logs from the Docker Compose stack
	docker compose logs -f

# ---------------------------------------------------------------------------
# Cleanup / setup
# ---------------------------------------------------------------------------

clean: ## Remove build artifacts (target/)
	cargo clean

install: ## Build and install the binary into ~/.cargo/bin
	cargo install --path .
