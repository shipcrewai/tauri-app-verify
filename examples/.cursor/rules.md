---
description: "Auto-trigger Tauri UI verification after saving frontend files"
globs:
  - "*.tsx"
  - "*.jsx"
  - "*.css"
  - "*.scss"
  - "*.less"
  - "*.html"
  - "*.vue"
  - "*.svelte"
alwaysApply: false
---

# Auto-trigger Tauri UI verification

This rule tells Cursor to verify the Tauri UI whenever a frontend source file is saved. It uses the `self_verify` tool from the `tauri-app-verify` MCP server to capture the current webview state and return an AI assessment.

## When to run

Whenever a file matching the globs above is saved, invoke the `self_verify` tool with the project root and a short description of the change.

## Tool invocation

```json
{
  "tool": "self_verify",
  "arguments": {
    "project_path": ".",
    "mode": "live",
    "description": "Updated component styling"
  }
}
```

Use `mode: "autonomous"` when you want a clean, deterministic build instead of attaching to the running dev server.

> **Note:** The `tauri-app-verify` MCP server is intentionally client-agnostic. The `.cursor` directory contains Cursor-specific configuration only; no server-side code is tied to Cursor.
