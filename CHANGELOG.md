# Changelog

All notable changes to MCPlex are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.8.4] - 2026-12-30

### Fixed
- **Dashboard Brand Favicons (`src/observe/dashboard.rs`, `src/observe/assets/`)**: Embedded compile-time vector SVG (`/favicon.svg`) and multi-resolution `16x16`/`32x32`/`48x48` ICO (`/favicon.ico`) brand favicons matching the MCPlex dashboard header logo, linked both in `DASHBOARD_HTML` `<head>`, and exempted static `/favicon.svg` and `/favicon.ico` routes in `dashboard_auth_middleware` so browser tab icons render even when `gateway.dashboard_api_key` is active while keeping all `/api/*` routes fail-closed (`401 Unauthorized`). Feedback courtesy of Heinrich Krupp.
- **Glama Manifest & Docker Builder (`glama.json`, `Dockerfile`)**: Aligned `glama.json` to the Glama `server.json` schema and bumped the multi-stage Docker builder image to `rust:1.100-slim-bookworm` (`MSRV 1.89+`).
- **Documentation (`README.md`)**: Added an MCP Memory Service full-profile metatool routing configuration example and updated ecosystem security links to `custodian-seal`.

### Testing
- 66 Rust tests passing (`cargo test --all-features`), including 3 new end-to-end dashboard router tests verifying favicon `<link>` tags, MIME/cache/`nosniff` headers, ICO header bytes, and `dashboard_api_key` middleware boundaries.

## [0.8.3] - 2026-12-22

### Security
- **Fail-Closed API Key Revocation & Hot-Reload Authentication (`GHSA-5q48-rw4j-gm3h`)**: Fixed a fail-open condition in `auth_and_rate_limit_middleware` (`src/protocol/transport.rs`) where disabling the final enabled entry in `[api_keys]` (when no static `gateway.api_key` was set) caused `auth_required` to evaluate to `false` instead of rejecting unauthenticated `/mcp` and `/sse` requests with `HTTP 401`. Authentication now stays enforced whenever any `[api_keys]` entry is configured (even if all entries have `enabled = false`), whenever `security.enable_rbac = true`, whenever `gateway.require_auth = true`, or whenever authentication was previously active during the process session (latched across hot-reloads on both gateway and dashboard unless `gateway.require_auth = false` is explicitly set with zero keys/RBAC). Reported by [@LHMisme420](https://github.com/LHMisme420) via GitHub Private Vulnerability Reporting.
- **Whitespace-Only Credential & Contradictory Policy Validation**: Hardened `validate_config` (`src/config.rs`) to reject whitespace-only strings (`"   "`) in `gateway.api_key`, `gateway.dashboard_api_key`, `api_keys` keys, and `api_keys` role names, and to reject contradictory `gateway.require_auth = false` configurations when keys or RBAC are present.

### Testing
- 63 Rust tests passing (`cargo test --all-features`), including 7 new fail-closed credential revocation, hot-reload latch, RBAC middleware boundary, dashboard auth latch, and whitespace validation regression tests.

## [0.8.2] - 2026-12-21

### Security
- **Resource & Prompt RBAC Wildcard Hardening**: Restricted implicit server-wide access on `resources/list`, `resources/read`, `prompts/list`, and `prompts/get` to full-server wildcards (`*`, `*/*`, `<server>/*`) in `src/security/rbac.rs`, `src/security/mod.rs`, and `src/protocol/transport.rs`, preventing narrow tool patterns (such as `*/list_*` or `fs/read_file`) from granting server-wide resource or prompt access. Added explicit `allowed_resources`, `blocked_resources`, `allowed_prompts`, and `blocked_prompts` role patterns in `src/config.rs`.
- **Cross-Server FQN Cache Key Isolation**: Keyed `ToolCache` reads and writes in `src/protocol/transport.rs` on canonical `server/tool` FQN instead of bare tool name so identically named tools across different upstream servers never share cached payloads.
- **Private Vulnerability Reporting & `SECURITY.md`**: Enabled GitHub Private Vulnerability Reporting on the repository and added `SECURITY.md` documenting supported versions, disclosure procedure, and gateway security boundaries.

### Fixed
- **Multi-Server Colliding Tool FQN Disambiguation**: Tracked colliding bare tool names across three or more upstream servers in `src/protocol/multiplexer.rs` and emitted canonical `server/tool` FQN in `tools/list` (`passthrough`, `legacy`) and `mcplex_find_tools` (`name` and `fqn` fields) whenever bare names collide.
- **Windows `PATHEXT` Stdio Command Resolution**: Resolved bare stdio commands (such as `npx`, `npm`, `node`, `uvx`, `python`) via `PATH` and `PATHEXT` (`.com`, `.exe`, `.bat`, `.cmd`) on Windows in `src/protocol/stdio.rs` without invoking a shell.
- **HTTP 202 Accepted for JSON-RPC Notifications**: Returned `202 Accepted` with an empty body for JSON-RPC notifications (requests without an `id`) in `src/protocol/transport.rs` per the MCP Streamable HTTP specification.
- **Hot-Reload Config Filename Filtering**: Filtered directory file-watcher events in `src/config.rs` to match only the target configuration file so sibling file writes (such as `audit.jsonl` or editor backups) do not trigger spurious reloads.
- **Keyword Router Identifier Tokenization**: Updated `tokenize()` in `src/router/keyword.rs` to split `snake_case`, `kebab-case`, slash-delimited, and dot-delimited identifiers into searchable tokens.
- **AgentLens Ingest Bearer Authentication**: Added optional `agentlens.api_key` (falling back to `AGENTLENS_API_KEY`) in `src/config.rs` and `src/observe/agentlens_bridge.rs` to attach `Authorization: Bearer <key>` on `/api/ingest` requests.

### Testing
- 56 Rust tests passing (`cargo test --all-features`).

## [0.8.1] - 2026-12-14

### Fixed
- **Model Context Window Corrections**: Corrected context window values across `README.md`, `mcplex.toml`, and `src/observe/dashboard.rs` for `GPT-6.1 Terra` (`1.05M`), `GPT-6 Luna` (`1.05M`), `Claude Opus 5.5` (`1M`), `Claude Sonnet 5.5` (`1M`), `Claude Haiku 5.5` (`1M`), `Gemini 4 Carbon` (`1M`), `Gemini 4 Neon` (`1M`), `DeepSeek V4 Pro` (`1M`), `Grok 4.7` (`500K`), and `Llama 4` (`1M (Maverick) / 10M (Scout)`).
- **MCP Client Matrix**: Replaced non-existent `"Gemini Spark"` client label in `README.md` with `Gemini CLI / Google Antigravity`.
- **Changelog Sync**: Added `[0.8.0]` and `[0.8.1]` release entries (MCP wire protocol remains `2025-11-25` in the gateway and `bridge.mjs`, noting the newer `2026-07-28` spec).

## [0.8.0] - 2026-12-14

### Security
- **Resource & Prompt RBAC Enforcement**: Enforced `trusted_role` and per-server `allowed_roles` across `resources/list`, `resources/read`, `prompts/list`, and `prompts/get` in `src/protocol/transport.rs` and `src/security/`.
- **Supply-Chain CVE Remediation (`Cargo.lock`)**: Updated 130 crates (including `quinn-proto`, `quinn-udp`, `rustls`, `rustls-webpki`, `webpki-roots`, `tokio`, `anyhow`) to resolve all 14 RUSTSEC advisories (`cargo audit --no-fetch`: 0 vulnerabilities).
- **Origin-Locked CORS & Strict Security Headers**: Replaced `CorsLayer::permissive()` on gateway and dashboard with exact loopback and configured origin validation (`gateway.cors_origins`) and added `Content-Security-Policy`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, and `Referrer-Policy: no-referrer`.
- **Dashboard Bearer Auth & Offline Font Stack**: Added an in-page API key bar in `src/observe/dashboard.rs` storing `dashboard_api_key` locally and sending `Authorization: Bearer <key>`, and removed external Google Fonts references for strict CSP compliance.
- **Dynamic Hot-Reload Auth & Rate Limiter**: Updated gateway and dashboard auth middleware to read keys and roles dynamically from `AppState`, with atomic `RateLimiter` RPS updates on config reload.
- **Input, Memory & Process Hardening**: Validated inner `real_params` in `handle_meta_call_tool`, used constant-time multi-tenant key comparison without short-circuit, replaced recursive glob matching with iterative O(P*T) matching (`src/util.rs`), capped `RateLimiter` buckets at 10,000, escaped env vars in TOML expansion (`src/config.rs`), aborted tasks/killed stdio child processes on `Drop` (`src/protocol/stdio.rs`), fixed audit log rotation off-by-one (`src/security/audit.rs`), and added request timeout + 10MB max response size in `bridge.mjs`.

### Changed
- **December 2026 Model Horizon**: Updated `README.md`, `mcplex.toml`, and `src/observe/dashboard.rs` to December 2026 frontier models (`GPT-6.3 Astra`, `GPT-6.2 Sol`, `GPT-6.1 Terra`, `GPT-6 Luna`, `Claude Fable 5.2`, `Claude Mythos 5.2`, `Claude Opus 5.5`, `Claude Sonnet 5.5`, `Claude Haiku 5.5`, `Gemini 4 Carbon`, `Gemini 4 Neon`, `Gemini 3.8 Flash`, `DeepSeek V4 Pro`, `Grok 4.7`, `Llama 4`).

### Testing
- 44 Rust tests passing (`cargo test --all-features`).

## [0.7.3] - 2026-10-13

### 🔒 Security & RBAC
- **Spoofed `X-MCPlex-Role` header stripping (CRITICAL)** - `auth_and_rate_limit_middleware` now unconditionally removes any client-supplied `x-mcplex-role` header before evaluating authentication or role binding, preventing unauthenticated or single-key callers from spoofing `X-MCPlex-Role: admin`.
- **Canonical FQN security evaluation & upstream bare-name dispatch** - `dispatch_real_tool` now resolves `(server_name, bare_name)` first, evaluates `SecurityEngine::is_tool_allowed` against the canonical `server/tool` FQN, keys `ToolCache` by bare tool name, and passes the bare tool name to upstream MCP servers even when invoked via `server/tool`.
- **Per-server `allowed_roles` enforcement** - `AllowlistEngine` and `SecurityEngine` now enforce `servers[].allowed_roles` when RBAC is enabled.
- **Role-filtered tool discovery** - `trusted_role` is now passed through `tools/list` (`passthrough` and `legacy` modes), `mcplex_find_tools`, and `mcplex_list_categories` so callers only see tools permitted for their role.
- **Dashboard XSS protection & HTML route exemption** - Added `escapeHtml()` across dynamic server, tool, and event rendering in `DASHBOARD_HTML`, and exempted `GET /` on the dashboard server from header-only API key lockout while keeping `/api/*` gated when `dashboard_api_key` is set.

### 🐛 Fixed
- **Stdio child `stderr` pipe drain & `kill_on_drop(true)`** - `StdioConnection::connect` now sets `cmd.kill_on_drop(true)` and spawns a background task to drain child `stderr` lines via `tracing::debug!`, preventing child process deadlocks when the OS stderr pipe buffer fills.
- **Hot-reload bare filename support** - `watch_config` now falls back to `Path::new(".")` when `config_path.parent()` returns an empty path (e.g. `--config mcplex.toml`) and triggers on both `EventKind::Modify` and `EventKind::Create`.
- **AgentLens bridge live wiring & underflow fix** - Wired `state.agentlens` into `dispatch_real_tool` (tool calls and security blocks) and `handle_meta_find_tools` (routing events), and replaced `total_tools - selected_tools` with `total_tools.saturating_sub(selected_tools)`.
- **Rust toolchain & Docker compatibility** - Replaced `.is_multiple_of()` calls in `src/util.rs` and `src/router/semantic.rs` with standard modulo/bitwise operators and updated `Dockerfile` builder image to `rust:1.88-slim`.
- **`bridge.mjs` auth & port fallback** - Added `MCPLEX_API_KEY` header forwarding (`Authorization: Bearer` and `X-API-Key`) and fixed default port fallback to `443` (HTTPS) / `80` (HTTP).

### 🤖 October 2026 Frontier Model Horizon
- **Updated model compatibility matrix** across `README.md`, `mcplex.toml`, and dashboard UI to October 2026 flagships: OpenAI (`GPT-6 Astra`, `GPT-6.1 Sol`, `GPT-5`, `o3 / o3-mini`), Anthropic (`Claude Opus 5.5`, `Claude Sonnet 5.5`, `Claude Haiku 5.5`, `Claude Fable 5.1`), Google DeepMind (`Gemini 4 Argon`, `Gemini 3.8 Pro`, `Gemini 3.8 Flash`), DeepSeek (`DeepSeek V3 / R1`), xAI (`Grok 4.7`), and Meta (`Llama 3.3 70B`). Removed retired `Claude 3.7 Sonnet`.
- **Updated The Forge integration docs & configs** to use current Forge MCP tools (`forge_orchestrate`, `forge_build`, `forge_score`, `forge_consensus`, `forge_research`, `forge_chat`).

## [0.7.2] - 2026-09-27

### 🤖 Model Ecosystem & Reasoning Refresh
- **DeepSeek V3 / R1 integration** - Added DeepSeek open frontier and reasoning models to the built-in dashboard with dedicated `.mp-deepseek` styling and to the `mcplex.toml` reference.
- **Extended reasoning models** - Documented support and configuration for OpenAI `o3` / `o3-mini` and Anthropic extended reasoning models in the README compatibility table.
- **Dashboard models grid** - Upgraded dashboard compatible models panel to dynamically reflect current frontier models with provider badges.

## [0.7.1] - 2026-07-21

### 🔒 Security
- **RBAC self-assertion bypass (HIGH)** - `dispatch_real_tool` fell back to a client-supplied `_mcplex_role` request param whenever no server-verified role was established (i.e. no `api_key`/`api_keys` configured). Any caller could self-assert `role: "admin"` and bypass RBAC entirely. Role now comes exclusively from the auth middleware's server-verified `trusted_role` - the client-controlled fallback has been removed.
- **Dashboard authentication** - `/api/*` dashboard routes had no authentication, only permissive CORS. Added optional `gateway.dashboard_api_key`; when set, all dashboard API routes require a matching `Authorization: Bearer` or `X-API-Key` header (constant-time compared). Unset by default for backward compatibility, with a startup warning recommending a localhost-only bind in that case.
- **Cross-tenant cache leakage** - the tool response cache was keyed only by tool name + arguments, so in a multi-key deployment one tenant's cached response could be served to another. Cache entries are now partitioned by caller role.
- **Empty-string secrets from unset env vars** - `${ENV_VAR}` expansion silently produced an empty string for unset variables, which could make `gateway.api_key`/`dashboard_api_key`/`api_keys` resolve to `""` and turn "auth required" into a no-op. `validate_config` now rejects empty-string keys/roles at startup instead of silently bypassing auth.
- **Audit log redaction list expanded** - added `pwd`, `auth`, `cookie`, `session`, `bearer` to the sensitive-key redaction list used before writing audit log entries.
- **RBAC-without-auth warning** - startup now warns when `security.enable_rbac = true` but no `api_key`/`api_keys` are configured, since every tool call will correctly deny-by-default in that configuration (previously silent).

### ✨ Features
- **Configurable stdio handshake timeout** (fixes [#20](https://github.com/ModernOps888/mcplex/issues/20)) - the initial stdio MCP handshake (`initialize`) previously used a hardcoded 30s timeout shared with steady-state tool calls, causing spurious failures for servers with a slow cold start (e.g. `npx` resolving/downloading a package on first run). The handshake timeout is now independently configurable via `security.default_handshake_timeout_secs` (global default, 30s) and `servers[].handshake_timeout_secs` (per-server override), fully decoupled from `security.request_timeout_secs`, which now applies only to steady-state requests once connected.
- **`0 = no timeout` is now implemented** for both `request_timeout_secs` and `default_handshake_timeout_secs` - previously documented but never actually honored anywhere in the code; a `0` value now waits indefinitely instead of timing out immediately.

### 🧪 Testing
- 38 tests passing (up from 32) - new regression tests for the RBAC self-assertion fix, role-partitioned cache, and handshake-timeout config parsing/defaults.

## [0.7.0] - 2026-07-21

### 🤖 Model Ecosystem Refresh (July 2026)
- **Compatible Models panel** in the built-in dashboard - colour-coded provider badges listing all 9 active frontier models: GPT-5.6 Sol/Terra/Luna, Claude Fable 5/Mythos 5/Sonnet 5, Gemini 3.5 Flash/3.1 Pro, Grok 4.5
- **Ecosystem footer** in the dashboard - clickable links to AgentLens, The Forge, and GitHub; displays current MCP protocol version (2025-11-25)

### ✨ Features
- **Expanded server examples** in `mcplex.toml` and `examples/` - added `memory`, `fetch` (uvx), `brave-search`, `postgres`, `sequential-thinking`, and `forge` (The Forge MCP) server blocks covering the most widely used 2026 MCP servers
- **The Forge integration docs** - new README section with example config for connecting The Forge multi-model arena as an MCP server; Forge tool table (`forge_run_arena`, `forge_evolve`, `forge_research`, `forge_benchmark`)
- **Compatible AI Models table** in README - full July 2026 model matrix with provider, MCP client, and recommended use case

### 🐛 Fixed
- **Python example protocol version** - corrected stale `2025-03-26` → `2025-11-25` in the README custom agent snippet
- **CHANGELOG version links** - added missing `[0.4.0]`, `[0.5.0]`, `[0.6.0]` GitHub compare links (previously only went back to 0.3.0)

### 📝 Documentation
- `examples/production.toml` - switched to `semantic` routing (recommended for 10+ servers); added 6 new server blocks
- `examples/dev-team.toml` - switched to `semantic` routing; added `memory`, `fetch`, `thinking` servers; expanded developer role allowlist
- `mcplex.toml` - models reference comment block documenting July 2026 frontier models with cost-tier annotations

### 🧪 Testing
- 31 tests passing (unchanged - no Rust source changes; all changes are docs, config, and embedded HTML)

## [0.6.0] - 2026-07-04

### 🔒 Security
- **Audit log secret redaction** - Values under sensitive keys (`password`, `token`, `api_key`, `secret`, `credential`, etc.) are recursively replaced with `[REDACTED]` before hitting disk; credentials never persist in `audit.jsonl`
- **Spoof-proof rate limiting** - Client identity now comes from the real socket address (`ConnectInfo`), falling back to the first `X-Forwarded-For` hop only behind proxies; header spoofing no longer evades limits
- **Auth/rate-limit denial telemetry** - `auth_denied` and `rate_limited` security events now recorded in metrics and visible in the dashboard event stream
- **Resource/prompt audit coverage** - `resources/read` and `prompts/get` are now written to the audit trail (`resource_read` / `prompt_get` events); resource URIs capped at 2048 chars

### 🐛 Fixed
- **Panic on token-savings underflow** - `tools/list` in meta-tool mode panicked (debug builds) when fewer real tools than meta-tools were connected; now uses saturating arithmetic. Found via live smoke test.

### 🧪 Testing
- 2 new audit redaction tests (31 total)
- Live smoke test verified: health, initialize, meta-tool listing, input-validation rejection, security counters, dashboard GUI markers

## [0.5.0] - 2026-07-04

### 🔒 Security by Design
- **Constant-time API key comparison** - Gateway key verification no longer leaks timing information
- **Trusted role binding for multi-tenant keys** - Authenticated API keys resolve to their configured RBAC role at the middleware layer; the server-side `X-MCPlex-Role` header now takes precedence over the client-supplied `_mcplex_role` param, closing a role self-assertion hole
- **Tool call input validation** - Tool names restricted to `[A-Za-z0-9/_.-]` (max 128 chars); arguments capped at 64KB with max JSON nesting depth of 16; invalid calls rejected with `-32602` before reaching upstream servers
- **1MB request body limit** on the gateway endpoint (defense against memory-exhaustion payloads)
- **Security event telemetry** - New `EventType::Security` with `security_events`, `blocked_tool_calls`, and `rejected_tool_calls` global counters
- **RBAC enforcement through meta-tools** - `mcplex_call_tool` proxy dispatch now carries the authenticated role end-to-end

### ✨ Features & GUI
- **Dashboard security cards** - "Blocked Calls" and "Rejected Inputs" metric cards with error highlighting
- **Security-posture pill** - Live RBAC/Audit status indicator in the dashboard header
- **Security events in the live event stream** - 🛡️ styled entries for blocks and rejections
- **Dynamic version display** - CLI banner and dashboard header render the crate version automatically (no more stale hardcoded versions)
- **VS Code / GitHub Copilot integration** - Documented `.vscode/mcp.json` setup plus a ready-to-copy template at `examples/vscode-mcp.json`, bringing meta-tool token savings into IDE agent sessions

### 🧪 Testing
- 6 new unit tests covering constant-time comparison, tool-name validation, argument size/depth limits

## [0.4.0] - 2026-06-20

### 🔴 Critical Fixes
- **Wired up Prometheus metrics endpoint** - `/api/prometheus` on dashboard port now returns Prometheus-compatible metrics for scraping (was defined in `export.rs` but never mounted to a route)
- **Wired up AgentLens bridge** - `[agentlens]` config section now actually creates and uses the bridge for event forwarding to the AgentLens timeline UI (was fully implemented but never instantiated)
- **Fixed bridge.mjs protocol version** - Updated from `2024-11-05` to `2025-11-25` to match gateway (was a protocol mismatch causing potential negotiation issues)
- **Fixed RBAC default-allow** - When RBAC is enabled but no role is provided, access is now **denied by default** for security (was incorrectly allowing all access)
- **Removed unused `which` crate** - Eliminated dead dependency from Cargo.toml

### 🟡 Code Quality
- **Extracted shared utilities** - `glob_match()`, `now_iso8601()`, `days_to_ymd()`, and `is_leap_year()` deduplicated into new `src/util.rs` module (was duplicated across rbac.rs, allowlist.rs, metrics.rs, and audit.rs)
- **VecDeque for ring buffers** - Replaced O(n) `Vec::remove(0)` with O(1) `VecDeque::pop_front()` in metrics event buffer and per-tool duration tracking
- **Connection pooling** - Reuse shared `reqwest::Client` across HTTP upstream calls instead of creating a new client per request (better connection reuse and performance)
- **Removed `#![allow(dead_code)]`** - All dead code issues resolved; global suppression no longer needed
- **Fixed `is_multiple_of()` usage** - Replaced nightly-only API with standard modulo operator for broader Rust version compatibility
- **4 new unit tests** - Added tests for shared utility functions (glob_match, ISO 8601 formatting, leap year, epoch date conversion)

### 🟢 Protocol Upgrade
- **MCP spec 2025-11-25** - Updated protocol version from `2025-03-26` to current stable `2025-11-25` across all 4 hardcoded locations (multiplexer.rs, stdio.rs, transport.rs, bridge.mjs)
- **Bridge protocol sync** - Bridge now sends matching protocol version to gateway

### 📝 Documentation
- Updated Dockerfile to Rust 1.85-slim (from 1.82)
- Bumped version to 0.4.0 across Cargo.toml and banner
- Added this CHANGELOG entry

## [0.3.0] - 2026-04-11

### Added
- **Meta-tool pattern** for standard MCP client compatibility ([#2](https://github.com/ModernOps888/mcplex/issues/2))
  - `mcplex_find_tools(query)` - natural-language tool discovery
  - `mcplex_call_tool(name, arguments)` - routed execution via meta-tool
  - `mcplex_list_categories()` - browse server groups and tool counts
  - Works with Claude Code, Claude Desktop, Cursor, Windsurf, and all standard MCP clients
- **IDF-weighted semantic routing** for higher-quality tool matching ([#3](https://github.com/ModernOps888/mcplex/issues/3))
- **Server-name boosting** - queries mentioning a server name get an automatic relevance boost
- **Router mode configuration** - `metatool` (default), `passthrough`, and `legacy` modes

### Fixed
- Noisy log warnings for standard MCP lifecycle methods (`notifications/initialized`, `completion/complete`) now silenced ([#3](https://github.com/ModernOps888/mcplex/issues/3))
- Cosmetic server name duplication in `serverInfo.name` during initialization ([#3](https://github.com/ModernOps888/mcplex/issues/3))

### Changed
- Default router mode changed from `legacy` to `metatool` for out-of-the-box compatibility with all MCP clients

## [0.2.0] - 2026-04-10

### Added
- **Persistent stdio connections** - long-lived child processes with multiplexed JSON-RPC
- **Proper MCP handshake** - `initialize` + `notifications/initialized` for all transports
- **Full resource support** - discovery, listing, and reading from upstream servers
- **Full prompt support** - discovery, listing, and `prompts/get` forwarding
- **Real SSE streaming** - live server status events with keepalive
- **Response caching** - auto-detect read-only tools, configurable TTL
- **Multi-tenant API keys** - key-to-role mapping for shared deployments
- **RBAC + Audit** - role-based tool access control with structured audit logs
- **Dockerfile + docker-compose** for containerised deployments
- **QUICKSTART guide** for rapid onboarding
- **CI/CD pipeline** - GitHub Actions for build, test, and release automation
- **Log rotation** - automatic audit log rotation at configurable size (default 100 MB, 5 backups)
- **Rate limiting** - per-client token-bucket rate limiter with burst allowance

### Changed
- Stdio transport redesigned from spawn-per-request to persistent connection model
- Release workflow triggers on `v*` tags with cross-platform binary builds

## [0.1.0] - 2026-04-09

### Added
- **Initial release** of MCPlex - The MCP Smart Gateway
- Semantic tool routing with character n-gram embeddings and cosine similarity
- Keyword routing via TF-IDF matching
- Security engine with RBAC, tool allowlists/blocklists, and structured audit logging
- Real-time observability dashboard with global metrics and per-tool stats
- Hot-reload configuration (file-watch with zero downtime)
- Streamable HTTP transport support
- API key authentication with environment variable expansion
- Prometheus-compatible `/api/metrics` endpoint
- CLI with `--config`, `--verbose`, `--listen`, `--dashboard`, and `--check` options
- MIT licensed

[0.8.4]: https://github.com/ModernOps888/mcplex/compare/v0.8.3...v0.8.4
[0.8.3]: https://github.com/ModernOps888/mcplex/compare/v0.8.2...v0.8.3
[0.8.2]: https://github.com/ModernOps888/mcplex/compare/v0.8.1...v0.8.2
[0.8.1]: https://github.com/ModernOps888/mcplex/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/ModernOps888/mcplex/compare/v0.7.3...v0.8.0
[0.7.3]: https://github.com/ModernOps888/mcplex/compare/dfea99e...v0.7.3
[0.7.2]: https://github.com/ModernOps888/mcplex/compare/v0.7.1...dfea99e
[0.7.1]: https://github.com/ModernOps888/mcplex/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/ModernOps888/mcplex/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/ModernOps888/mcplex/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/ModernOps888/mcplex/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/ModernOps888/mcplex/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/ModernOps888/mcplex/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/ModernOps888/mcplex/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/ModernOps888/mcplex/releases/tag/v0.1.0
