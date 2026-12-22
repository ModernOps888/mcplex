# Security Policy

## Supported Versions

Only the latest release branch receives security updates. Users running `v0.8.2` or earlier should upgrade to `v0.8.3` or newer.

| Version | Supported |
| ------- | --------- |
| 0.8.3+  | Yes       |
| <= 0.8.2 | No       |

## Reporting a Vulnerability

Please do **not** report undisclosed security vulnerabilities in public GitHub issues, discussions, or pull requests.

Use **GitHub Private Vulnerability Reporting** on this repository:

1. Navigate to [https://github.com/ModernOps888/mcplex/security/advisories/new](https://github.com/ModernOps888/mcplex/security/advisories/new) (or open the **Security** tab and click **Report a vulnerability**).
2. Include the affected MCPlex version or commit hash, your `mcplex.toml` configuration shape (with secrets redacted), reproduction steps or regression tests, and impact assessment.

We review private advisory submissions promptly, coordinate fixes and regression tests privately inside the GitHub Security Advisory workspace, and credit reporters upon publication unless anonymity is requested.

## Security Boundary Scope

MCPlex enforces gateway-layer access and transport controls:

- Constant-time API key authentication (`gateway.api_key`, `api_keys`, `gateway.dashboard_api_key`)
- Role-based access control (RBAC) across tools, resources, and prompts (`allowed_tools`, `blocked_tools`, `allowed_resources`, `blocked_resources`, `allowed_prompts`, `blocked_prompts`, and per-server `allowed_roles`)
- Canonical `server/tool` FQN evaluation and response cache key isolation
- Spoof-proof `X-MCPlex-Role` stripping and socket-bound per-IP rate limiting
- Tool-name character validation and JSON argument size/depth limits (64 KB / max depth 16)
- Sensitive-key redaction in `audit.jsonl`
- Strict origin-locked CORS and HTTP security headers on gateway and dashboard endpoints

Out of scope for the gateway itself:

- Content-level prompt injection or MCP tool-poisoning inspection inside upstream tool descriptions, arguments, or responses. Only connect trusted upstream MCP servers and isolate each upstream server with least-privilege OS/container sandboxing.
