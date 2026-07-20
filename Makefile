# Makefile for tauri-app-verify
# Default target shows available commands.

.PHONY: help build test run run-sse lint fmt check clean install docker-build docker-run docker-run-sse compose-up compose-down coverage coverage-html coverage-open install-coverage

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

# ---------------------------------------------------------------------------
# Coverage
# ---------------------------------------------------------------------------

install-coverage: ## Install the cargo-llvm-cov coverage tool
	cargo install cargo-llvm-cov

coverage: ## Run tests and print aggregate line coverage
	@cargo llvm-cov --lcov --summary-only 2>/dev/null | awk '/^LF:/ {lf+=substr($$0,4)} /^LH:/ {lh+=substr($$0,4)} END {printf "Line coverage: %d / %d (%.1f%%)\n", lh, lf, (lh/lf)*100}'

coverage-html: ## Generate an HTML coverage report under target/coverage
	cargo llvm-cov --html --output-dir target/coverage

coverage-open: ## Generate and open an HTML coverage report in the default browser
	cargo llvm-cov --html --open --output-dir target/coverage
