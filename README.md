<div align="center">

# 🚀 MCPlex: The MCP Smart Gateway

**Keyword & n-gram tool routing • API-key RBAC & audit logging • Real-time observability**

[![Glama Score](https://glama.ai/mcp/servers/ModernOps888/mcplex/badges/score.svg)](https://glama.ai/mcp/servers/ModernOps888/mcplex)
[![License: MIT](https://img.shields.io/badge/License-MIT-cyan.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Built%20with-Rust-orange.svg)](https://www.rust-lang.org/)
[![MCP](https://img.shields.io/badge/MCP-2025--11--25-blue.svg)](https://modelcontextprotocol.io)

*Stop dumping 50k tokens of tool definitions into your LLM's context window.*
*MCPlex intelligently routes only the tools your agent actually needs.*

</div>

---

## The Problem

Every developer building multi-agent AI systems with MCP hits the same wall:

| Pain Point | Impact |
|-----------|--------|
| 🧠 **Context Bloat** | 20+ MCP servers = 50k+ tokens of tool definitions consuming your context window |
| 🔓 **No Centralized Access Control** | No API-key auth, RBAC, rate limits, or audit trails across MCP servers |
| 👁️ **Blind Operations** | Can't track costs, latency, or debug wrong tool selection |
| 🔄 **Restart Required** | Config changes require full restart in production |
| 🕸️ **N×M Complexity** | Orchestrating dozens of servers is an integration nightmare |

## The Solution

MCPlex is a **single-binary Rust gateway** that sits between your AI agent and MCP servers:

```
Your Agent ──→ MCPlex Gateway ──→ GitHub MCP     (stdio, persistent)
                    │           ──→ Slack MCP      (stdio, persistent)
                    │           ──→ Database MCP   (HTTP)
                    │           ──→ Filesystem MCP (stdio, persistent)
                    ▼
            🧠 Smart Routing (70-90% token savings)
            🔒 RBAC + Audit Logs + API Key Auth
            📊 Real-time Dashboard + Prometheus
            📦 Response Caching (auto-detect read-only)
            🔑 Multi-Tenant (API key → role mapping)
            🔥 Hot-reload Config
```

### Transport Support

MCPlex supports **both** MCP transport types as a first-class citizen:

| Transport | Discovery | Runtime Calls | Connection Model |
|-----------|-----------|---------------|-----------------|
| **Stdio** | ✅ Full MCP handshake | ✅ Multiplexed JSON-RPC | Persistent child process (long-lived) |
| **Streamable HTTP** | ✅ Full MCP handshake | ✅ Standard HTTP POST | Stateless (connection pooling) |

Stdio servers are spawned at startup and kept alive for the gateway's lifetime. The MCP handshake (`initialize` → `notifications/initialized`) runs once, then all subsequent `tools/call`, `resources/read`, and `prompts/get` requests are multiplexed over the same stdin/stdout pipe using JSON-RPC ID correlation.

## ⚡ Quick Start

### 1. Install (One Command)

**Windows (PowerShell, zero Rust required, works under default ExecutionPolicy):**

```powershell
$p="$env:TEMP\mcplex-install.ps1"; irm https://github.com/ModernOps888/mcplex/releases/latest/download/install.ps1 -OutFile $p; powershell -ExecutionPolicy Bypass -File $p; Remove-Item $p -Force
```

**Linux / macOS (uses prebuilt release binary with fail-closed SHA-256 verification when available, or falls back to Cargo):**

```bash
f="$(mktemp)" && curl -fsSL https://github.com/ModernOps888/mcplex/releases/latest/download/install.sh -o "$f" && sh "$f"; rm -f "$f"
```

**Or build from source** ([Rust 1.89+](https://rustup.rs/)):

```bash
git clone https://github.com/ModernOps888/mcplex.git
cd mcplex
cargo build --release
```

> **Note:** If installing with Cargo, use `cargo install --git https://github.com/ModernOps888/mcplex --locked` rather than `cargo install mcplex` (the `mcplex` crate name on crates.io is a separate project).

### 2. Configure

```bash
cp mcplex.toml my-config.toml
# Edit my-config.toml with your MCP servers
```

**Minimal config for stdio servers:**

```toml
[gateway]
listen = "127.0.0.1:3100"
dashboard = "127.0.0.1:9090"

[router]
strategy = "keyword"  # Default: TF-IDF keyword matching ("semantic" enables 256-dim FNV-1a n-gram hashing)

[[servers]]
name = "filesystem"
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"]

[[servers]]
name = "memory"
command = "npx"
args = ["-y", "@modelcontextprotocol/server-memory"]
```

### 3. Run

```bash
./target/release/mcplex --config my-config.toml

# Expected output:
# 🔌 Spawning stdio server 'filesystem': npx ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"]
# 🤝 MCP handshake complete for 'filesystem'
# 📡 Server 'filesystem': 11 tools, 0 resources, 0 prompts
# 🔌 Spawning stdio server 'memory': npx ["-y", "@modelcontextprotocol/server-memory"]
# 🤝 MCP handshake complete for 'memory'
# 📡 Server 'memory': 3 tools, 0 resources, 0 prompts
# ⚡ MCPlex gateway listening on 127.0.0.1:3100
```

### 4. Connect Your Agent

Point your MCP client to `http://127.0.0.1:3100/mcp` and open the dashboard at `http://127.0.0.1:9090`.

## 🚀 Running as a Service (Deployment)

For persistent environments, run MCPlex as a background service to ensure it starts automatically on boot and restarts if it crashes.

### Linux (`systemd`)

Create a systemd unit file at `/etc/systemd/system/mcplex.service`:

```ini
[Unit]
Description=MCPlex Gateway
After=network.target

[Service]
Type=simple
User=your_user
WorkingDirectory=/path/to/mcplex
ExecStart=/usr/local/bin/mcplex --config /path/to/mcplex/mcplex.toml
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
```

Enable and start the service:
```bash
sudo systemctl daemon-reload
sudo systemctl enable mcplex
sudo systemctl start mcplex
sudo systemctl status mcplex
```

### macOS (`launchd`)

Create a launchd plist file at `~/Library/LaunchAgents/com.modernops.mcplex.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.modernops.mcplex</string>
    <key>ProgramArguments</key>
    <array>
        <string>/usr/local/bin/mcplex</string>
        <string>--config</string>
        <string>/path/to/mcplex.toml</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>/tmp/mcplex.log</string>
    <key>StandardErrorPath</key>
    <string>/tmp/mcplex-error.log</string>
    <key>EnvironmentVariables</key>
    <dict>
        <key>PATH</key>
        <string>/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
    </dict>
</dict>
</plist>
```

Load and start the service:
```bash
launchctl load ~/Library/LaunchAgents/com.modernops.mcplex.plist
launchctl start com.modernops.mcplex
```

### Log Rotation

When running as a service, ensure you implement log rotation to prevent infinite log growth. For macOS, add an entry to `/etc/newsyslog.conf`; for Linux, use `logrotate`. MCPlex also has built-in audit log rotation configured via `max_log_size_mb`.

### Service Troubleshooting

| Issue | Resolution |
|-------|------------|
| Service fails to start immediately | Check your configuration file syntax by running `mcplex --check --config <path>` manually. |
| Port already in use | Verify no other service is bound to the `listen` port. Change `gateway.listen` in your config. |
| `launchd` permission errors | Ensure the `ProgramArguments` path is absolute and executable by the user. |
| Server respawn loop | Check the `StandardErrorPath` log for fatal bootstrap errors or missing dependencies (e.g., Node.js for `npx` servers). |

---

## 🔌 How to Connect Your Agent

MCPlex is a **transparent MCP proxy**: any MCP client that supports Streamable HTTP can connect to it. Your agent talks to MCPlex as if it were a single MCP server, and MCPlex handles multiplexing, routing, and security behind the scenes.

### Claude Code / Claude Desktop (Recommended: stdio bridge)

Claude Code and Claude Desktop use **stdio transport**. MCPlex ships a cross-platform bridge (`bridge.mjs`) that translates stdio ↔ HTTP. Works on **macOS, Windows, and Linux**.

Add a `.mcp.json` to your project root (Claude Code auto-discovers it):

```json
{
  "mcpServers": {
    "mcplex": {
      "command": "node",
      "args": ["/path/to/mcplex/bridge.mjs"],
      "env": {
        "MCPLEX_GATEWAY": "http://127.0.0.1:3100/mcp"
      }
    }
  }
}
```

For Claude Desktop, add the same config to `claude_desktop_config.json`.

### VS Code / GitHub Copilot (agent mode)

VS Code supports MCP servers natively. Add a `.vscode/mcp.json` to your workspace (or run **MCP: Add Server** from the Command Palette) pointing at the MCPlex bridge:

```json
{
  "servers": {
    "mcplex": {
      "type": "stdio",
      "command": "node",
      "args": ["/path/to/mcplex/bridge.mjs"],
      "env": {
        "MCPLEX_GATEWAY": "http://127.0.0.1:3100/mcp"
      }
    }
  }
}
```

A ready-to-copy template lives at [examples/vscode-mcp.json](examples/vscode-mcp.json).

With the default **meta-tool mode**, Copilot's agent sees just 3 gateway tools (~200 tokens) instead of every tool definition from every connected server, giving you the same 70-90% context savings inside your IDE session. Tool discovery happens on demand via `mcplex_find_tools`, and every call is still routed through RBAC, allowlists, audit logging, and the response cache.

### Cursor / Windsurf / HTTP-capable MCP Clients

Clients that support streamable HTTP can connect directly:

```json
{
  "mcpServers": {
    "mcplex-gateway": {
      "url": "http://127.0.0.1:3100/mcp"
    }
  }
}
```

### Custom Python Agent

```python
import requests

GATEWAY = "http://127.0.0.1:3100/mcp"
HEADERS = {"Authorization": "Bearer YOUR_API_KEY"}  # Optional

# Initialize
resp = requests.post(GATEWAY, json={
    "jsonrpc": "2.0", "id": 1, "method": "initialize",
    "params": {"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": "my-agent", "version": "1.0"}}
}, headers=HEADERS)

# List all tools (MCPlex aggregates from all servers)
resp = requests.post(GATEWAY, json={
    "jsonrpc": "2.0", "id": 2, "method": "tools/list"
}, headers=HEADERS)
tools = resp.json()["result"]["tools"]

# Call a tool (MCPlex routes to the right server automatically)
resp = requests.post(GATEWAY, json={
    "jsonrpc": "2.0", "id": 3, "method": "tools/call",
    "params": {"name": "create_issue", "arguments": {"repo": "my-repo", "title": "Bug fix"}}
}, headers=HEADERS)
```

### How It Catches Your Agent's Calls

MCPlex acts as a **man-in-the-middle proxy** for all MCP traffic:

```
Your Agent ──POST /mcp──→ MCPlex Gateway ──→ Upstream MCP Server
                              │                (persistent stdio or HTTP)
                              ├─ ✅ Auth check (constant-time API key compare)
                              ├─ 🚦 Rate limit check
                              ├─ 🧪 Input validation (name charset, 64KB / depth-16 args cap)
                              ├─ 🔒 RBAC + allowlist/blocklist (role bound to API key)
                              ├─ 📝 Audit log (every call)
                              └─ 📊 Metrics (latency, tokens, security events)
```

Every `tools/call` goes through the security engine and is logged. Every `tools/list` goes through the configured router (`keyword` by default, or optional `semantic` n-gram hashing). MCPlex enforces gateway-level authentication, RBAC, rate limits, input size/depth caps, and sensitive-key audit redaction; it does not inspect upstream tool descriptions or arguments for prompt injection or tool poisoning.

## 🤖 Compatible AI Models

MCPlex is model-agnostic and routes any MCP-compliant client traffic regardless of which LLM is driving it. These are the frontier models actively tested and validated with MCPlex:

| Model | Provider | Context | MCP Client | Best For |
|-------|----------|---------|-----------|----------|
| **GPT-6.3 Astra** | OpenAI | 1M / 1.05M | ChatGPT Work, custom | Flagship reasoning + autonomous agentic tasks |
| **GPT-6.2 Sol** | OpenAI | 1M / 1.05M | ChatGPT Work, custom | High-precision coding + system architecture |
| **GPT-6.1 Terra** | OpenAI | 1.05M | ChatGPT Work, custom | Balanced performance / cost |
| **GPT-6 Luna** | OpenAI | 1.05M | Custom, Cursor, IDEs | Fast, low-latency economy tasks |
| **Claude Fable 5.2** | Anthropic | 1M | Claude Code, Claude Desktop | Long-horizon extended reasoning |
| **Claude Mythos 5.2** | Anthropic | 1M | Claude Code, Claude Desktop | Frontier multi-agent synthesis |
| **Claude Opus 5.5** | Anthropic | 1M | Claude Code, Claude Desktop | Frontier multi-step agent workflows & deep code |
| **Claude Sonnet 5.5** | Anthropic | 1M | Claude Code, Cursor, Windsurf | High-speed coding + everyday agentic tasks |
| **Claude Haiku 5.5** | Anthropic | 1M | Claude Code, custom | Ultra-low-latency tool routing & subagents |
| **Gemini 4 Carbon** | Google DeepMind | 1M | Gemini CLI / Google Antigravity, custom | Frontier multimodal + massive-context synthesis |
| **Gemini 4 Neon** | Google DeepMind | 1M | Gemini CLI / Google Antigravity, custom | Fast multimodal + enterprise Workspace integration |
| **Gemini 3.8 Flash** | Google DeepMind | 1M | Gemini CLI / Google Antigravity, custom | High-throughput, cost-efficient agent loops |
| **DeepSeek V4 Pro** | DeepSeek | 1M | Custom, Open-WebUI, Ollama | Open frontier reasoning, cost efficiency |
| **Grok 4.7** | xAI | 500K | Custom / open-weight stacks | Real-time reasoning, competitive coding |
| **Llama 4** | Meta | 1M (Maverick) / 10M (Scout) | Ollama, vLLM, local stacks | Self-hosted open-weights tool execution |

The meta-tool pattern (3 gateway tools, ~200 tokens) is particularly effective with models that have smaller default context budgets, and MCPlex's token savings become even more impactful as model costs rise.

> **Context savings scale with model pricing.** With GPT-6.3 Astra and Claude Opus 5.5 at frontier pricing, eliminating 40k tokens of tool definitions per request translates to measurable cost reduction at scale.

## 🧠 Smart Tool Routing (Meta-Tool Discovery)

Instead of dumping all tool definitions into your LLM's context upfront, MCPlex uses a **meta-tool pattern** that works with **every standard MCP client** with no custom extensions needed:

| Scenario | Initial `tools/list` Without MCPlex | Initial `tools/list` With MCPlex | Initial Schema Reduction |
|----------|-------------------------------------|----------------------------------|--------------------------|
| 5 servers, 50 tools | ~10,000 tokens | ~260 tokens (3 meta-tools) | **~97%** (net ~75-85% after 1 `mcplex_find_tools` call) |
| 10 servers, 100 tools | ~20,000 tokens | ~260 tokens (3 meta-tools) | **~98%** (net ~85-92% after 1 `mcplex_find_tools` call) |
| 20 servers, 200 tools | ~40,000 tokens | ~260 tokens (3 meta-tools) | **~99%** (net ~92-95% after 1 `mcplex_find_tools` call) |

> **Estimate note:** Net context savings depend on how many `mcplex_find_tools` queries an agent runs (each call returns up to `top_k` tool schemas, ~1,000 tokens for `top_k = 5`, and adds one LLM turn). The dashboard `Tokens Saved` counter is an approximate estimate (`~200` tokens per omitted tool per discovery/list call), not an exact tokenizer count.

### How It Works

When your agent calls `tools/list`, MCPlex returns **3 lightweight meta-tools** (~200 tokens) instead of all real tools:

```
Agent                        MCPlex Gateway
  │                               │
  ├──tools/list──────────────────►│  Returns: mcplex_find_tools, mcplex_call_tool,
  │                               │           mcplex_list_categories (~200 tokens)
  │                               │
  ├──mcplex_find_tools────────────►│  "store a memory"
  │◄──────────────────────────────┤  → [{name: "create_memory", desc: "...", inputSchema: {...}},
  │                               │     {name: "save_note", desc: "...", inputSchema: {...}}]
  │                               │
  ├──mcplex_call_tool─────────────►│  {name: "create_memory", arguments: {...}}
  │◄──────────────────────────────┤  → tool result (routed through security + cache + audit)
```

- **`mcplex_find_tools(query)`**: Search for tools by natural language intent. Returns matching tools with full schemas.
- **`mcplex_call_tool(name, arguments)`**: Execute a discovered tool. Routes through the full security/audit/cache pipeline.
- **`mcplex_list_categories()`**: Browse available tool categories (server groups) with tool counts.

This works with Claude Code, Claude Desktop, Cursor, Windsurf, and any other MCP client with no custom extensions or client-side plugins required.

**Real-world example ([MCP Memory Service](https://github.com/doobidoo/mcp-memory-service)):** Running `mcp-memory-service` behind MCPlex with `MCP_MEMORY_TOOL_PROFILE=full` lets MCPlex index all 29 individual memory tools (instead of the reduced 12-tool `core` profile) while keeping the client's initial `tools/list` at 3 meta-tools (~260 tokens). Querying `mcplex_find_tools` for `"memory cache statistics"` surfaces `memory_stats` on demand, which the agent then invokes via `mcplex_call_tool`:

```toml
[[servers]]
name = "memory"
command = "uvx"
args = ["--from", "mcp-memory-service[sqlite]", "memory", "server"]
env = { MCP_MEMORY_TOOL_PROFILE = "full" }
handshake_timeout_secs = 120  # Allows cold-start uvx wheel download on first run
```

### Routing Mode

MCPlex supports three routing modes via `router.mode`:

| Mode | Behavior | Client Compatibility |
|------|----------|---------------------|
| **`metatool`** (default) | Returns 3 gateway meta-tools; agent discovers real tools via `mcplex_find_tools` | ✅ All standard MCP clients |
| **`passthrough`** | Returns all real tools directly (no routing indirection) | ✅ All standard MCP clients |
| **`legacy`** | Uses `_mcplex_query` param extension for filtering | ❌ Custom clients only |

### Routing Strategy

Within `metatool` and `legacy` modes, MCPlex uses a routing strategy to rank tools:

- **`keyword`** (default): TF-IDF keyword matching (zero ML dependency)
- **`semantic`** (optional): Deterministic 256-dimensional FNV-1a character n-gram (2/3/4-gram) and word-bigram feature hashing with cosine similarity (not neural embeddings or external ML APIs)
- **`passthrough`**: No filtering (baseline)

```toml
[router]
mode = "metatool"            # "metatool", "passthrough", or "legacy"
strategy = "keyword"         # "keyword" (default), "semantic" (n-gram hashing), or "passthrough"
top_k = 5                    # Return top 5 most relevant tools
similarity_threshold = 0.3   # Minimum relevance score
cache_embeddings = true      # Cache n-gram feature vectors for repeated queries
```

## 🔒 Security Engine

### Role-Based Access Control (RBAC)

```toml
[security]
enable_rbac = true

[roles.developer]
allowed_tools = ["github/*", "database/query_*"]

[roles.admin]
allowed_tools = ["*"]

[roles.readonly]
allowed_tools = ["*/list_*", "*/get_*"]
blocked_tools = ["*/delete_*", "*/drop_*"]
```

> **Security scope:** MCPlex enforces gateway-layer controls: constant-time API key authentication, per-IP rate limiting, tool-name charset and JSON size/depth validation (64KB / depth 16), RBAC across tools/resources/prompts, per-server allowlists/blocklists, and audit logging with sensitive-key redaction. It does **not** scan upstream tool descriptions or tool arguments for prompt injection or MCP tool poisoning; only connect trusted upstream servers and sandbox each server independently.
>
> **Role trust boundary:** a caller's role is only ever established server-side, from a verified `api_key`/`api_keys` match, never from anything a client sends in the request body. When `enable_rbac = true` and no `api_key`/`api_keys` are configured, every tool call is denied by default (no role can be established), and the gateway logs a startup warning so this isn't mistaken for a bug. For resources and prompts, narrow tool wildcards (such as `*/list_*`) do not grant server-wide resource or prompt access; use full-server wildcards (`*`, `*/*`, `<server>/*`) or explicit `allowed_resources` / `allowed_prompts` patterns.

### Per-Server Tool Blocklists

```toml
[[servers]]
name = "database"
url = "http://localhost:8080/mcp"
blocked_tools = ["drop_table", "delete_*", "truncate_*"]
```

### Structured Audit Logging

Every tool invocation is logged as JSON Lines:

```json
{"timestamp":"2026-04-10T10:00:00Z","event":"tool_call","tool_name":"github/create_issue","server_name":"github","duration_ms":342,"trace_id":"a1b2c3d4"}
{"timestamp":"2026-04-10T10:00:01Z","event":"tool_blocked","tool_name":"database/drop_table","reason":"security_policy","trace_id":"e5f6g7h8"}
```

## 📊 Real-time Dashboard

Built-in observability dashboard at `http://localhost:9090`:

<div align="center">

![MCPlex Dashboard](docs/images/dashboard.png)

</div>

- **Global Metrics**: Total requests, tool calls, errors, approximate tokens saved (`~200` tokens per omitted tool per discovery/list call)
- **Per-Tool Stats**: Invocation count, avg/p50/p95/p99 latency
- **Server Fleet**: Connected servers, transport type, tool/resource/prompt counts
- **Live Event Stream**: Real-time feed of all gateway activity with latency tags

Glassmorphism design with animated gradients. Auto-refreshes every 3 seconds. Zero configuration.

By default the dashboard's `/api/*` routes are unauthenticated (fine for `127.0.0.1`-only binds), but if you expose the dashboard beyond localhost, set `gateway.dashboard_api_key` so requests need an `Authorization: Bearer <key>` (or `X-API-Key`) header:

```toml
[gateway]
dashboard_api_key = "${MCPLEX_DASHBOARD_API_KEY}"
```

## 📦 Response Caching

Avoid redundant upstream calls for read-only tools:

```toml
[cache]
enabled = true
ttl_seconds = 300     # 5 minute TTL
max_entries = 1000    # Max cached responses
```

Cached responses are partitioned by caller role, so a cache entry from one role/tenant is never served to another. MCPlex **auto-detects** read-only tools by prefix (`list_*`, `get_*`, `search_*`, `query_*`, `describe_*`, `show_*`). You can override with custom patterns:

```toml
[cache]
patterns = ["my_custom_tool", "expensive_*"]
```

Write operations (`create_*`, `update_*`, `delete_*`) are **never cached** by default.

## 🔑 Multi-Tenant API Keys

Map API keys to RBAC roles for team-based access:

```toml
[api_keys."sk-dev-team-abc123"]
role = "developer"
description = "Dev team key"

[api_keys."sk-admin-xyz789"]
role = "admin"
description = "Admin key"
```

When a request comes in with `Authorization: Bearer sk-dev-team-abc123`, MCPlex automatically applies the `developer` role's RBAC policies.

## 🔥 Hot-Reload Configuration

Config changes to RBAC rules, allowlists/blocklists, API keys, rate limits, and router settings apply without restarting (changes to `[[servers]]`, `[cache]`, or `[agentlens]` require a restart):

```bash
# Edit config while MCPlex is running
vim mcplex.toml

# MCPlex automatically detects changes:
# 🔄 Config file changed, reloading...
# ✅ Configuration reloaded successfully
```

## 📖 Full MCP Capability Support

MCPlex aggregates and forwards **all three** MCP capability types from upstream servers:

| Capability | List | Execute/Read | Routing |
|-----------|------|-------------|---------|
| **Tools** | `tools/list` → aggregated | `tools/call` → routed to owner | ✅ Semantic / Keyword |
| **Resources** | `resources/list` → aggregated | `resources/read` → routed by URI | Direct routing |
| **Prompts** | `prompts/list` → aggregated | `prompts/get` → routed by name | Direct routing |

## Configuration Reference

### `[gateway]`

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `listen` | string | `127.0.0.1:3100` | MCP client connection address |
| `dashboard` | string | - | Dashboard address (disabled if not set) |
| `hot_reload` | bool | `true` | Auto-reload config on file change |
| `name` | string | `mcplex` | Gateway instance name |
| `api_key` | string | - | API key for client auth (supports `${ENV}`) |
| `dashboard_api_key` | string | - | API key for the dashboard `/api/*` routes (supports `${ENV}`). If unset, the dashboard is unauthenticated; bind it to `127.0.0.1` in that case. |
| `cors_origins` | list | `[]` | Additional exact CORS origins allowed alongside localhost |
| `rate_limit_rps` | int | `0` | Max requests/sec per client (0 = unlimited) |

### `[router]`

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `mode` | string | `metatool` | `metatool`, `passthrough`, or `legacy` |
| `strategy` | string | `keyword` | `semantic`, `keyword`, or `passthrough` |
| `top_k` | int | `5` | Maximum tools returned per query |
| `similarity_threshold` | float | `0.3` | Minimum relevance score (0.0-1.0) |
| `cache_embeddings` | bool | `true` | Cache tool embeddings |

### `[security]`

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `enable_rbac` | bool | `false` | Enable role-based access control |
| `enable_audit_log` | bool | `false` | Enable structured audit logging |
| `audit_log_path` | string | `./logs/audit.jsonl` | Audit log file path |
| `max_log_size_mb` | int | `100` | Max log file size before rotation (keeps 5 backups) |
| `circuit_breaker_max_crashes` | int | `5` | Max crashes within the window before respawns are blocked |
| `circuit_breaker_window_secs` | int | `60` | Sliding window (seconds) for crash counting |
| `request_timeout_secs` | int | `30` | Steady-state per-request timeout for HTTP and stdio upstream calls, once connected (0 = no timeout) |
| `default_handshake_timeout_secs` | int | `30` | Default timeout for the initial stdio MCP handshake (`initialize`), before a server is considered failed and enters the respawn loop. Overridable per server via `servers[].handshake_timeout_secs` below. (0 = no timeout) |

### `[[servers]]`

| Key | Type | Required | Description |
|-----|------|----------|-------------|
| `name` | string | ✅ | Unique server name |
| `command` | string | ⚡ | Executable path for stdio transport |
| `args` | list | - | Command arguments |
| `url` | string | ⚡ | URL for HTTP transport |
| `env` | map | - | Environment variables (supports `${VAR}`) |
| `allowed_roles` | list | - | Roles allowed to access this server |
| `blocked_tools` | list | - | Tool blocklist patterns (glob) |
| `allowed_tools` | list | - | Tool allowlist patterns (glob) |
| `enabled` | bool | `true` | Enable/disable this server |
| `handshake_timeout_secs` | int | - | Per-server override for the initial stdio handshake timeout. Falls back to `security.default_handshake_timeout_secs` when unset. Useful for servers with a slow cold start, e.g. `npx` resolving/downloading a package on first run (0 = no timeout) |

⚡ = One of `command` or `url` is required

> **Note:** For stdio servers, `command` should be the **executable path** (e.g. `npx`, `/usr/bin/python3`). Additional arguments go in the `args` array.

> **Handshake timeout vs. request timeout:** the initial stdio `initialize` handshake and steady-state `tools/call` requests use two independent timeouts. A slow-starting server (e.g. `npx` fetching a package on first run) can be given a longer `handshake_timeout_secs` without loosening the timeout applied to every later tool call:
> ```toml
> [[servers]]
> name = "slow-npx-server"
> command = "npx"
> args = ["-y", "@some/mcp-server"]
> handshake_timeout_secs = 90  # default 30s, 0 = no timeout
> ```


### `[roles.<name>]`

| Key | Type | Description |
|-----|------|-------------|
| `allowed_tools` | list | Tool patterns this role can access (glob) |
| `blocked_tools` | list | Tool patterns this role cannot access (glob) |
| `allowed_resources` | list | Optional resource URI/FQN patterns this role can access (glob; defaults to full-server wildcard grants in `allowed_tools`) |
| `blocked_resources` | list | Optional resource URI/FQN patterns this role cannot access (glob) |
| `allowed_prompts` | list | Optional prompt name/FQN patterns this role can access (glob; defaults to full-server wildcard grants in `allowed_tools`) |
| `blocked_prompts` | list | Optional prompt name/FQN patterns this role cannot access (glob) |

**Glob Patterns:** `*` matches any characters, `?` matches a single character.
Examples: `github/*`, `*/query_*`, `database/get_?ser`

## Environment Variables

MCPlex supports `${ENV_VAR}` syntax in configuration:

```toml
[[servers]]
name = "github"
command = "npx"
args = ["-y", "@modelcontextprotocol/server-github"]
env = { GITHUB_TOKEN = "${GITHUB_TOKEN}" }
```

## Architecture

```
┌───────────────────────────────────────────────────────────┐
│                      MCPlex Gateway                        │
│                                                           │
│  ┌─────────────┐  ┌──────────────┐  ┌──────────────────┐ │
│  │  Semantic    │  │   Security   │  │   Observability  │ │
│  │  Router      │  │   Engine     │  │   Collector      │ │
│  │             │  │              │  │                  │ │
│  │ • Embeddings │  │ • RBAC       │  │ • Token Savings  │ │
│  │ • TopK Match │  │ • Allowlist  │  │ • Latency (p99)  │ │
│  │ • Caching   │  │ • Audit Log  │  │ • Dashboard      │ │
│  └──────┬──────┘  └──────┬───────┘  └────────┬─────────┘ │
│         └────────────┬───┘                    │           │
│                      ▼                        │           │
│      ┌───────────────────────────────┐        │           │
│      │     MCP Protocol Multiplexer  │◄───────┘           │
│      │     + Response Cache          │                    │
│      └──────────┬────────────────────┘                    │
└─────────────────┼─────────────────────────────────────────┘
                  │
    ┌─────────────┼─────────────────────┐
    ▼             ▼                     ▼
MCP Server    MCP Server           MCP Server
(stdio,       (stdio,              (HTTP,
 persistent)   persistent)          stateless)
```

## CLI Reference

```bash
mcplex [OPTIONS] [COMMAND]

Commands:
  doctor                 Check the health of a running gateway and its connected servers

Options:
  -c, --config <FILE>    Config file path [default: mcplex.toml]
  -v, --verbose          Enable verbose logging
  --listen <ADDR>        Override gateway listen address
  --dashboard <ADDR>     Override dashboard listen address
  --check                Validate config and exit
  -h, --help             Print help
  -V, --version          Print version
```

## 🛡️ Production Hardening

### API Key Authentication

Secure your gateway so only authorized agents can connect:

```toml
[gateway]
api_key = "${MCPLEX_API_KEY}"  # Set via environment variable
```

Clients authenticate via header:
```
Authorization: Bearer your-secret-key
# or
X-API-Key: your-secret-key
```

Health checks (`/health`) are always unauthenticated for load balancer probes.

### Rate Limiting

Prevent runaway agents from overwhelming your servers:

```toml
[gateway]
rate_limit_rps = 50  # Max 50 requests/sec per client (burst: 100)
```

Uses a per-client token bucket with 2x burst allowance. Returns `429 Too Many Requests` when exceeded.

### Log Rotation

Audit logs rotate automatically so they won't fill your disk:

```toml
[security]
enable_audit_log = true
audit_log_path = "./logs/audit.jsonl"
max_log_size_mb = 100  # Rotates at 100MB, keeps 5 backups
```

Files rotate as: `audit.jsonl` → `audit.jsonl.1` → ... → `audit.jsonl.5` (oldest deleted).

### Network Security

Bind to localhost only (default) for local agents:
```toml
[gateway]
listen = "127.0.0.1:3100"     # Localhost only
dashboard = "127.0.0.1:9090"  # Dashboard also localhost
```

For network access, use a reverse proxy (nginx/caddy) with TLS.

### Prometheus Monitoring

MCPlex exposes Prometheus-compatible metrics on the dashboard port for external monitoring:

- **`/api/metrics`**: JSON metrics endpoint
- **`/api/prometheus`**: Prometheus text exposition format (v0.4.0)

```
mcplex_requests_total 1234
mcplex_tool_calls_total 567
mcplex_errors_total 3
mcplex_tokens_saved_total 45000
mcplex_tool_duration_ms{tool="create_issue",quantile="0.95"} 142
```

## 🔍 AgentLens Integration

MCPlex pairs with [AgentLens](https://github.com/ModernOps888/agentlens) for full-stack agent observability. MCPlex handles execution and AgentLens handles visualization, covering 100% of the agent lifecycle. As of v0.4.0, the AgentLens bridge is **fully wired** and active when configured via the `[agentlens]` config section.

### Enable the Bridge (opt-in)

Add to your `mcplex.toml`:

```toml
[agentlens]
enabled = true
url = "http://127.0.0.1:3000/api/ingest"
session_name = "MCPlex Gateway"
```

Every tool call, security event, and routing decision is forwarded to AgentLens's timeline replay UI. The bridge is non-blocking (fire-and-forget), so it never slows down the gateway even if AgentLens is offline.

> **Note:** MCPlex works 100% independently without AgentLens. The bridge is entirely opt-in.

## 🔥 The Forge Integration

MCPlex pairs naturally with [The Forge](https://github.com/ModernOps888/the-forge), a multi-agent orchestration and code evolution platform that pits frontier models head-to-head on coding challenges.

The Forge exposes its own MCP server. Note that `the-forge-mcp` is not published on npm; clone and build [The Forge](https://github.com/ModernOps888/the-forge) locally, then point `command` at your local executable:

```toml
[[servers]]
name = "forge"
command = "/path/to/the-forge-mcp"
allowed_tools = ["forge_orchestrate", "forge_build", "forge_score", "forge_consensus", "forge_research", "forge_chat"]
allowed_roles = ["developer", "admin"]
```

With this setup, your agents can invoke Forge tools (multi-model orchestration, code builds, consensus scoring, research synthesis) through the same gateway, with full RBAC, audit logging, and token-saving routing applied automatically.

| Forge Tool | What It Does |
|------------|-------------|
| `forge_orchestrate` | Pit GPT-6.3 Astra / Claude Opus 5.5 / Gemini 4 Carbon / Grok 4.7 head-to-head on a coding task |
| `forge_build` | Execute multi-agent code generation and verification builds |
| `forge_score` | Score and rank candidate outputs against evaluation rubrics |
| `forge_consensus` | Synthesize multi-model consensus across competing solutions |
| `forge_research` | Deep-research a topic across multiple frontier models |
| `forge_chat` | Interactive multi-model consultation and review |

> MCPlex works 100% independently without The Forge. See [github.com/ModernOps888/the-forge](https://github.com/ModernOps888/the-forge) for setup.

## Known Limitations

- **Routing is lexical/n-gram hashing, not neural embeddings:** The default routing strategy is `keyword` (TF-IDF). The optional `semantic` strategy uses deterministic 256-dimensional FNV-1a character n-gram (2/3/4-gram) and word-bigram feature hashing with cosine similarity, without neural model weights or external API calls. It handles typos and subword variants well, but does not resolve pure synonyms with zero lexical overlap.
- **Security boundary (access control, not content inspection):** MCPlex enforces gateway-level API-key authentication, per-IP rate limiting, RBAC over tools/resources/prompts, per-server allowlists/blocklists, tool-name and JSON size/depth validation (64KB / depth 16), and sensitive-key redaction in `audit.jsonl`. It does not scan upstream tool descriptions for MCP tool poisoning or inspect tool arguments/results for prompt injection, SQL injection, or path traversal. Connect only trusted upstream servers and sandbox each server independently.
- **Approximate `Tokens Saved` telemetry and discovery trade-off:** `metatool` mode shrinks the initial `tools/list` response to 3 meta-tools (~260 tokens), but calling a tool requires a `mcplex_find_tools` round-trip that returns up to `top_k` full schemas and adds one LLM turn. The dashboard's `Tokens Saved` counter is an approximate estimate (`~200` tokens per omitted tool per discovery/list call), not an exact tokenizer measurement.
- **Partial hot-reload scope:** Editing the config file at runtime reloads RBAC roles, allowlists/blocklists, API keys, rate limits, and router settings. Changes to `[[servers]]`, `[cache]`, or `[agentlens]` require restarting `mcplex`.
- **Installation, Docker, and Windows stdio notes:** Prebuilt Windows `x86_64` binaries with SHA-256 `checksums.txt` are published on GitHub Releases (`install.ps1`); on Linux/macOS, `install.sh` downloads a matching prebuilt release binary when published or automatically falls back to `cargo install --git https://github.com/ModernOps888/mcplex --locked`. The minimal `debian:bookworm-slim` Docker image does not bundle Node.js or Python, so stdio servers using `npx`/`uvx` require a custom image (remote Streamable HTTP servers work out of the box). On native Windows, bare commands such as `npx`, `node`, `uvx`, and `python` are automatically resolved via `PATH` + `PATHEXT`.

## Contributing

Contributions are welcome! Please:

1. Fork the repository
2. Create a feature branch (`git checkout -b feature/amazing-feature`)
3. Run `cargo fmt && cargo clippy -- -D warnings && cargo test`
4. Commit your changes (`git commit -m 'Add amazing feature'`)
5. Push to the branch (`git push origin feature/amazing-feature`)
6. Open a Pull Request

## License

MIT License: see [LICENSE](LICENSE) for details.

## 🔧 Recent Changes (v0.8.4: Dashboard Brand Favicons, Docker Builder Bump &amp; Glama Schema Sync)

- **Dashboard Brand Favicons (`src/observe/dashboard.rs`, `src/observe/assets/favicon.svg`, `src/observe/assets/favicon.ico`)**: Added embedded vector SVG (`/favicon.svg`) and multi-resolution `16x16`/`32x32`/`48x48` ICO (`/favicon.ico`) favicons matching the MCPlex header logo, wired `<link rel="icon">` tags into the dashboard HTML `<head>`, and exempted static favicon routes in `dashboard_auth_middleware` while keeping `/api/*` fail-closed (`66/66` Rust tests passing).
- **Docker Builder &amp; Glama Schema Alignment (`Dockerfile`, `glama.json`)**: Updated multi-stage Docker builder to `rust:1.100-slim-bookworm` (`MSRV 1.89+`) and aligned `glama.json` to the Glama `server.json` schema.

<details>
<summary>Previous (v0.8.3: Fail-Closed API Key Revocation &amp; Hot-Reload Auth Hardening)</summary>

- **Fail-Closed API Key Revocation (`GHSA-5q48-rw4j-gm3h`, `src/protocol/transport.rs`, `src/config.rs`, `src/main.rs`)**: Fixed a fail-open condition where setting `enabled = false` on the final managed entry in `[api_keys]` (without a static `gateway.api_key`) caused `/mcp` and `/sse` to stop requiring authentication instead of returning `HTTP 401`. Authentication now remains enforced whenever any `[api_keys]` entry exists (including when all entries are disabled), whenever `security.enable_rbac = true`, whenever `gateway.require_auth = true`, or once authentication has been active during the running session across hot-reloads (applied to both gateway and dashboard `/api/*`). Reported via coordinated disclosure by [@LHMisme420](https://github.com/LHMisme420).
- **Whitespace Secret &amp; Policy Validation (`src/config.rs`)**: Rejected whitespace-only strings in `gateway.api_key`, `gateway.dashboard_api_key`, `api_keys` keys, and role bindings, and added 7 regression tests (`63/63` Rust tests passing).

</details>

<details>
<summary>Previous (v0.8.2: RBAC Resource/Prompt Hardening, FQN Disambiguation &amp; Windows Stdio Fixes)</summary>

- **Resource &amp; Prompt RBAC Wildcard Hardening (`src/security/rbac.rs`, `src/security/mod.rs`, `src/protocol/transport.rs`, `src/config.rs`)**: Restricted implicit server-wide resource and prompt access to full-server wildcards (`*`, `*/*`, `<server>/*`) so narrow tool patterns (such as `*/list_*` or `fs/read_file`) no longer grant server-wide `resources/*` or `prompts/*` access. Added explicit `allowed_resources`, `blocked_resources`, `allowed_prompts`, and `blocked_prompts` role options.
- **Cross-Server FQN Cache Key Isolation (`src/protocol/transport.rs`, `src/protocol/cache.rs`)**: Keyed `ToolCache` lookups and stores by canonical `server/tool` FQN rather than bare tool name so identically named tools across different upstream servers never share cached results.
- **Multi-Server Colliding Tool FQN Disambiguation (`src/protocol/multiplexer.rs`, `src/protocol/transport.rs`)**: Preserved bare-name collision tracking across 3+ upstream servers and emitted canonical `server/tool` FQN in `tools/list` and `mcplex_find_tools` (`name` and `fqn`) whenever a bare name is ambiguous.
- **Windows `PATHEXT` Stdio Resolution, HTTP 202 Notifications, Hot-Reload Filter &amp; AgentLens Bearer Auth**: Resolved bare Windows stdio commands (`npx`, `node`, `uvx`, `python`) via `PATH` + `PATHEXT` without shell invocation, returned HTTP `202 Accepted` with empty body for JSON-RPC notifications, filtered file-watcher reload events to the target config filename, split `snake_case`/`kebab-case`/dotted identifiers in the keyword router, added `agentlens.api_key` (`AGENTLENS_API_KEY`) Bearer auth, and added `SECURITY.md` with GitHub Private Vulnerability Reporting (`56/56` Rust tests passing).

</details>

<details>
<summary>Previous (v0.8.1: Model Context Window &amp; Client Matrix Corrections)</summary>

- **Corrected Model Context Windows (`README.md`, `mcplex.toml`, `src/observe/dashboard.rs`)**: Updated context window limits across docs, config reference, and dashboard UI to match December 2026 provider specs: `GPT-6.1 Terra` (`1.05M`), `GPT-6 Luna` (`1.05M`), `Claude Opus 5.5` / `Sonnet 5.5` / `Haiku 5.5` (`1M`), `Gemini 4 Carbon` / `Neon` (`1M`), `DeepSeek V4 Pro` (`1M`), `Grok 4.7` (`500K`), and `Llama 4` (`1M (Maverick) / 10M (Scout)`).
- **MCP Client Naming Fix (`README.md`)**: Replaced non-existent `"Gemini Spark"` client label with `Gemini CLI / Google Antigravity`.
- **Release &amp; Changelog Sync (`Cargo.toml`, `CHANGELOG.md`)**: Bumped crate version to `0.8.1` and documented `0.8.0` and `0.8.1` releases in `CHANGELOG.md`.

</details>

<details>
<summary>Previous (v0.8.0: CVE Remediation, Runtime Security Hardening &amp; Dec 2026 Models)</summary>

- **Supply-Chain CVE Remediation (`Cargo.lock`)**: Updated 130 crates (`quinn-proto 0.11.19`, `quinn-udp 0.5.16`, `rustls 0.23.49`, `rustls-webpki 0.103.17`, `webpki-roots 1.0.12`, `tokio 1.54.2`, `anyhow 1.0.105`) resolving all 14 RUSTSEC advisories (`cargo audit --no-fetch`: 0 vulnerabilities).
- **Resource &amp; Prompt RBAC Enforcement (`src/protocol/transport.rs`, `src/security/`)**: Enforced `trusted_role` and per-server `allowed_roles` across `resources/list`, `resources/read`, `prompts/list`, and `prompts/get`.
- **Dynamic Hot-Reload Auth &amp; Rate Limiter (`transport.rs`, `dashboard.rs`, `config.rs`)**: Gateway and dashboard auth middleware now read keys and roles dynamically from `AppState`, and `RateLimiter` updates `rps` atomically so revoked keys and rate limits take effect immediately on reload.
- **Origin-Locked CORS &amp; Strict Security Headers**: Replaced `CorsLayer::permissive()` on gateway and dashboard with exact loopback/configured origin validation (`is_loopback_origin`, `gateway.cors_origins`) and added `Content-Security-Policy`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, and `Referrer-Policy: no-referrer`.
- **Dashboard Bearer Auth &amp; Offline Font Stack (`src/observe/dashboard.rs`)**: Added an in-page API key bar storing `dashboard_api_key` locally and sending `Authorization: Bearer <key>`, and removed external Google Fonts links for strict CSP compliance.
- **Input, Memory &amp; Process Hardening**: Validated inner `real_params` in `handle_meta_call_tool`, switched multi-tenant API key comparison to constant-time scan without short-circuit, replaced recursive glob matching with iterative O(P*T) two-pointer matching (`src/util.rs`), capped `RateLimiter` buckets at 10,000, escaped env vars in TOML expansion (`src/config.rs`), aborted tasks/killed stdio child processes on `Drop` (`src/protocol/stdio.rs`), fixed audit log rotation off-by-one (`src/security/audit.rs`), and added request timeout + 10MB max response size in `bridge.mjs`.
- **December 2026 Frontier Model Horizon**: Updated `dashboard.rs`, `mcplex.toml`, and README to December 2026 active models (`GPT-6.3 Astra`, `GPT-6.2 Sol`, `GPT-6.1 Terra`, `GPT-6 Luna`, `Claude Fable 5.2`, `Claude Mythos 5.2`, `Claude Opus 5.5`, `Claude Sonnet 5.5`, `Claude Haiku 5.5`, `Gemini 4 Carbon`, `Gemini 4 Neon`, `Gemini 3.8 Flash`, `DeepSeek V4 Pro`, `Grok 4.7`, `Llama 4`).

</details>

<details>
<summary>Previous (v0.7.3: October 2026 Model Horizon &amp; Security Hardening)</summary>

- **Spoofed Role Header Stripping (CRITICAL)**: `auth_and_rate_limit_middleware` now unconditionally strips any client-supplied `X-MCPlex-Role` header at middleware entry before evaluating authentication, preventing unauthenticated or single-key callers from spoofing `X-MCPlex-Role: admin`.
- **Canonical FQN Security &amp; Upstream Bare-Name Dispatch**: `dispatch_real_tool` now resolves `(server_name, bare_name)` first, evaluates `SecurityEngine::is_tool_allowed` against the canonical `server/tool` FQN, keys `ToolCache` by bare tool name, and forwards the bare tool name to upstream MCP servers even when invoked via `server/tool`.
- **Per-Server `allowed_roles` Enforcement**: `AllowlistEngine` and `SecurityEngine` now enforce `servers[].allowed_roles` alongside tool-level RBAC rules, propagating `trusted_role` across `tools/list` (passthrough &amp; legacy), `mcplex_find_tools`, and `mcplex_list_categories`.
- **Stdio Child `stderr` Drain &amp; `kill_on_drop(true)`**: Stdio child processes now spawn a background task draining `stderr` to `tracing::debug!` so verbose upstream servers never deadlock on a full OS pipe buffer, and clean up child processes on drop.
- **Hot-Reload Bare Filename Fix**: `watch_config` now falls back to `.` when `config_path.parent()` is empty (e.g. `--config mcplex.toml`) and handles `EventKind::Create` for atomic editor saves.
- **Dashboard XSS Hardening &amp; HTML Serving**: Escaped all dynamic server/tool/event fields in `DASHBOARD_HTML`, exempted `GET /` on the dashboard from header-only API key lockout so browsers can load the page shell, and fixed the 7-card `.metrics-grid` layout.
- **AgentLens Bridge Live Wiring &amp; Saturating Arithmetic**: Wired `state.agentlens` into `dispatch_real_tool` and `handle_meta_find_tools` via non-blocking background tasks and fixed `total_tools.saturating_sub(selected_tools)` underflow.
- **October 2026 Frontier Model Horizon**: Updated README, `mcplex.toml`, and dashboard model matrix to October 2026 flagships and removed retired `Claude 3.7 Sonnet`.

</details>

<details>
<summary>Previous (v0.7.1: Security Hardening &amp; Configurable Handshake Timeout)</summary>

- **RBAC Self-Assertion Bypass Fixed (HIGH)**: `dispatch_real_tool` previously fell back to a client-supplied `_mcplex_role` request param whenever no server-verified role was established (e.g. no `api_key`/`api_keys` configured). Any caller could self-assert `role: "admin"` and bypass RBAC entirely. The role now comes exclusively from the auth middleware's server-verified `trusted_role`.
- **Dashboard Authentication**: `/api/*` dashboard routes were previously unauthenticated. Added optional `gateway.dashboard_api_key`; when set, dashboard routes require a matching `Authorization: Bearer`/`X-API-Key` header. Unset by default (backward compatible), with a startup warning to bind localhost-only in that case.
- **Role-Partitioned Cache**: The tool response cache is now partitioned by caller role, closing a cross-tenant leakage gap in multi-key deployments.
- **Empty-Secret Rejection**: `validate_config` now rejects `gateway.api_key`/`dashboard_api_key`/`api_keys` that resolve to an empty string (e.g. from an unset `${ENV_VAR}`), instead of silently turning "auth required" into a no-op.
- **Configurable Stdio Handshake Timeout** (fixes [#20](https://github.com/ModernOps888/mcplex/issues/20)): the initial `initialize` handshake and steady-state tool calls now use independent timeouts: `security.default_handshake_timeout_secs` (global, default 30s) and `servers[].handshake_timeout_secs` (per-server override) for the handshake, vs. `security.request_timeout_secs` for steady-state calls. Fixes spurious failures on slow-cold-start servers (e.g. `npx` downloading a package on first run). `0 = no timeout` is now actually implemented for both.
- **Audit Redaction List Expanded**: added `pwd`, `auth`, `cookie`, `session`, `bearer` to the sensitive-key redaction list.
- **38 tests passing** (up from 32): new regression tests for the RBAC fix, cache partitioning, and handshake-timeout config.

</details>

<details>
<summary>Previous (v0.7.0: Model Ecosystem Refresh)</summary>

- **Compatible Models Dashboard Panel**: Built-in dashboard now shows a `🤖 Compatible Models` panel with colour-coded provider badges for all active frontier models.
- **Ecosystem Footer**: Dashboard footer now links to AgentLens, The Forge, and GitHub with the current MCP protocol version displayed.
- **Expanded Server Examples**: `mcplex.toml` and `examples/` updated with `memory`, `fetch`, `brave-search`, `postgres`, `sequential-thinking`, and `forge` (The Forge MCP) server blocks.
- **The Forge Integration**: New README section with example config and tool table for connecting [The Forge](https://github.com/ModernOps888/the-forge) multi-model arena as an MCP server.
- **Compatible AI Models Table**: Full model matrix in the README with MCP client and use-case guidance.
- **Fixed** Python example protocol version `2025-03-26` → `2025-11-25`.
- **Fixed** missing CHANGELOG comparison links for v0.4.0-v0.6.0.

</details>

<details>
<summary>Previous (v0.6.0: Audit Hardening &amp; Denial Telemetry)</summary>

- **Audit Log Secret Redaction**: Values under sensitive keys (`password`, `token`, `api_key`, `secret`, `credential`, etc.) are recursively replaced with `[REDACTED]` before hitting disk; credentials never persist in `audit.jsonl`.
- **Spoof-Proof Rate Limiting**: Client identity now comes from the real socket address (`ConnectInfo`), falling back to the first `X-Forwarded-For` hop only behind proxies; header spoofing no longer evades limits.
- **Auth/Rate-Limit Denial Telemetry**: `auth_denied` and `rate_limited` security events now recorded in metrics and visible in the dashboard event stream.
- **Resource/Prompt Audit Coverage**: `resources/read` and `prompts/get` are now written to the audit trail (`resource_read` / `prompt_get` events); resource URIs capped at 2048 chars.
- **Panic Fix**: `tools/list` in meta-tool mode no longer panics when fewer real tools than meta-tools are connected (saturating arithmetic).
- **2 new audit redaction tests** (31 total); live smoke test verified end-to-end.

</details>

<details>
<summary>Previous (v0.5.0: Security by Design)</summary>

- **Constant-Time API Key Verification**: Key comparison is no longer vulnerable to timing side-channels.
- **Trusted Role Binding**: Multi-tenant API keys now bind their RBAC role at the middleware layer (`X-MCPlex-Role` injected server-side). Clients can no longer self-assert a role via `_mcplex_role` when authenticated.
- **Tool Call Input Validation**: Tool names are restricted to a safe charset (max 128 chars); arguments are capped at 64KB with a max JSON nesting depth of 16. Malformed calls are rejected before touching upstream servers.
- **Request Body Limit**: Gateway rejects request bodies over 1MB.
- **Security Telemetry**: New `security_events`, `blocked_tool_calls`, and `rejected_tool_calls` counters, surfaced as dashboard cards plus a live security-posture pill (RBAC/Audit status) in the header.
- **VS Code / GitHub Copilot Integration**: Documented `.vscode/mcp.json` setup with a ready-to-copy template ([examples/vscode-mcp.json](examples/vscode-mcp.json)) for token-saving meta-tool routing inside IDE sessions.
- **Dynamic Version Banner**: CLI banner and dashboard header now display the crate version automatically.

</details>

<details>
<summary>Previous (v0.3.1: Hardening)</summary>

- **Shared HTTP Client**: Replaced per-call `reqwest::Client::new()` with a pooled static client. Enables HTTP/2 connection reuse, TLS session resumption, and 30s request timeouts.
- **Circuit Breaker Config**: `circuit_breaker_max_crashes`, `circuit_breaker_window_secs`, and `request_timeout_secs` are now configurable in `[security]` (previously hardcoded).
- **Env-Var Expansion Fix**: `${ENV_VAR}` expansion now uses a single-pass cursor instead of a `while`-loop, preventing infinite loops if a resolved value itself contains `${`.
- **Rate Limiter Memory Fix**: Stale client IP entries are now pruned every 100 checks (entries idle >5 min), preventing unbounded HashMap growth.

</details>

---

<div align="center">

**Built with 🦀 Rust for the AI agent community**

*If MCPlex saves your context window, give it a ⭐*

</div>

---

## Interactive Live Showcase & Infinity Tech Stack Ecosystem

- **MCPlex Interactive Live Showcase & Semantic Router Simulator:** [https://infinitytechstack.uk/mcplex](https://infinitytechstack.uk/mcplex)
- **Companion Course (MCP Academy, Free):** [https://infinitytechstack.uk/mcp](https://infinitytechstack.uk/mcp)
- **Companion Gateways & Verification:** [Custodian Seal](https://infinitytechstack.uk/custodian-seal) · [ChronoFact](https://infinitytechstack.uk/chronofact) · [Project SPINE](https://infinitytechstack.uk/spine) · [AgentLens](https://infinitytechstack.uk/agentlens)
