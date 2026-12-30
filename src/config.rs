// MCPlex — Configuration Module
// Hot-reloadable TOML configuration with CLI overrides

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tracing::{error, info, warn};

/// Root configuration structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub gateway: GatewayConfig,
    #[serde(default)]
    pub router: RouterConfig,
    #[serde(default)]
    pub security: SecurityConfig,
    #[serde(default)]
    pub cache: CacheConfig,
    #[serde(default)]
    pub servers: Vec<ServerConfig>,
    #[serde(default)]
    pub roles: HashMap<String, RoleConfig>,
    /// API key → role mapping for multi-tenant access
    #[serde(default)]
    pub api_keys: HashMap<String, ApiKeyConfig>,
    /// Optional: Forward events to AgentLens for visualization
    /// MCPlex works 100% independently without this — opt-in only
    #[serde(default)]
    pub agentlens: AgentLensConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayConfig {
    /// Address to listen for MCP client connections
    #[serde(default = "default_listen")]
    pub listen: String,
    /// Address for the observability dashboard
    pub dashboard: Option<String>,
    /// Enable hot-reload of configuration
    #[serde(default = "default_true")]
    pub hot_reload: bool,
    /// Server name for identification
    #[serde(default = "default_server_name")]
    pub name: String,
    /// API key for gateway authentication (optional — if set, clients must provide it)
    /// Supports ${ENV_VAR} expansion, e.g. "${MCPLEX_API_KEY}"
    pub api_key: Option<String>,
    /// Maximum requests per second per client (0 = unlimited)
    #[serde(default)]
    pub rate_limit_rps: u32,
    /// API key for the observability dashboard (optional — if unset, the
    /// dashboard is unauthenticated and should only be bound to localhost).
    /// Supports ${ENV_VAR} expansion, e.g. "${MCPLEX_DASHBOARD_API_KEY}"
    pub dashboard_api_key: Option<String>,
    /// Additional allowed CORS origins (exact origin strings, e.g. "https://app.example.com").
    /// Localhost / loopback origins and the configured bind address are always allowed.
    #[serde(default)]
    pub cors_origins: Vec<String>,
    /// Explicit gateway authentication policy override:
    /// - `None` (default): require auth whenever `api_key`, any `api_keys` entry (even disabled),
    ///   or `security.enable_rbac` is configured, and stay fail-closed across hot-reloads.
    /// - `Some(true)`: always require auth on `/mcp` and `/sse` (fails closed with 401 if no valid key exists).
    /// - `Some(false)`: explicitly allow unauthenticated access when no keys or RBAC are configured.
    #[serde(default)]
    pub require_auth: Option<bool>,
}

impl AppConfig {
    /// Returns true when gateway authentication is configured as required on this snapshot.
    /// Checks `!self.api_keys.is_empty()` rather than only enabled keys so disabling or revoking
    /// the final managed API key fails closed with HTTP 401 instead of disabling authentication.
    pub fn is_gateway_auth_configured(&self) -> bool {
        self.gateway.require_auth == Some(true)
            || self.gateway.api_key.is_some()
            || !self.api_keys.is_empty()
            || self.security.enable_rbac
    }

    /// Returns true when dashboard `/api/*` authentication is configured on this snapshot.
    pub fn is_dashboard_auth_configured(&self) -> bool {
        self.gateway.dashboard_api_key.is_some()
    }

    /// Synchronize fail-closed session authentication latches with a newly loaded configuration.
    /// Once gateway or dashboard authentication has been enabled during a process session,
    /// removing keys on hot-reload keeps the latch set (`true`) unless `gateway.require_auth`
    /// is explicitly set to `Some(false)`.
    pub fn update_auth_session_latches(
        &self,
        auth_ever_enabled: &std::sync::atomic::AtomicBool,
        dashboard_auth_ever_enabled: &std::sync::atomic::AtomicBool,
    ) {
        if self.is_gateway_auth_configured() {
            auth_ever_enabled.store(true, std::sync::atomic::Ordering::SeqCst);
        } else if self.gateway.require_auth == Some(false) {
            auth_ever_enabled.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        if self.is_dashboard_auth_configured() {
            dashboard_auth_ever_enabled.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterConfig {
    /// Routing strategy: "semantic", "keyword", or "passthrough"
    #[serde(default = "default_strategy")]
    pub strategy: RouterStrategy,
    /// Routing mode: "metatool", "passthrough", or "legacy"
    /// - metatool: Expose 3 gateway meta-tools (works with ALL standard MCP clients)
    /// - passthrough: Return all real tools directly (no routing indirection)
    /// - legacy: Use _mcplex_query param extension (requires custom client)
    #[serde(default = "default_mode")]
    pub mode: RouterMode,
    /// Number of top tools to return per query
    #[serde(default = "default_top_k")]
    pub top_k: usize,
    /// Cache tool embeddings for faster routing
    #[serde(default = "default_true")]
    pub cache_embeddings: bool,
    /// Minimum similarity score threshold (0.0 - 1.0)
    #[serde(default = "default_threshold")]
    pub similarity_threshold: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityConfig {
    /// Enable role-based access control
    #[serde(default)]
    pub enable_rbac: bool,
    /// Enable structured audit logging
    #[serde(default)]
    pub enable_audit_log: bool,
    /// Path for audit log file
    #[serde(default = "default_audit_path")]
    pub audit_log_path: String,
    /// Maximum audit log file size in MB before rotation
    #[serde(default = "default_max_log_size")]
    pub max_log_size_mb: u64,
    /// Circuit breaker: max crashes within the window before respawns are blocked
    #[serde(default = "default_cb_max_crashes")]
    pub circuit_breaker_max_crashes: usize,
    /// Circuit breaker: sliding window duration in seconds
    #[serde(default = "default_cb_window_secs")]
    pub circuit_breaker_window_secs: u64,
    /// Per-server request timeout in seconds for HTTP upstream calls, and the
    /// steady-state per-request timeout for stdio upstream calls once
    /// connected (0 = no timeout). See `default_handshake_timeout_secs` for
    /// the separate timeout that covers the initial stdio handshake.
    #[serde(default = "default_request_timeout")]
    pub request_timeout_secs: u64,
    /// Default timeout in seconds for the initial stdio MCP handshake
    /// (`initialize`) before a server is considered failed and enters the
    /// respawn loop. Can be overridden per server via
    /// `servers[].handshake_timeout_secs`. 0 = no timeout.
    #[serde(default = "default_handshake_timeout")]
    pub default_handshake_timeout_secs: u64,
}

/// Cache configuration for tool response caching
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheConfig {
    /// Enable tool response caching
    #[serde(default)]
    pub enabled: bool,
    /// TTL in seconds for cached responses
    #[serde(default = "default_cache_ttl")]
    pub ttl_seconds: u64,
    /// Maximum number of cached entries
    #[serde(default = "default_cache_max")]
    pub max_entries: usize,
    /// Tool patterns to cache (empty = auto-detect read-only tools)
    #[serde(default)]
    pub patterns: Vec<String>,
}

/// API key configuration for multi-tenant access
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyConfig {
    /// Role name this API key maps to
    pub role: String,
    /// Description of this key holder
    #[serde(default)]
    pub description: String,
    /// Whether this key is active
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    /// Unique name for this server
    pub name: String,
    /// Command to start the server (stdio transport)
    pub command: Option<String>,
    /// Arguments for the command
    #[serde(default)]
    pub args: Vec<String>,
    /// URL for remote server (streamable HTTP transport)
    pub url: Option<String>,
    /// Transport type override
    #[serde(default)]
    pub transport: TransportType,
    /// Environment variables for the server process
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// Roles allowed to access this server
    #[serde(default)]
    pub allowed_roles: Vec<String>,
    /// Specific tools to block from this server
    #[serde(default)]
    pub blocked_tools: Vec<String>,
    /// Specific tools to allow (if set, only these are allowed)
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// Whether this server is enabled
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Override for how long the initial stdio MCP handshake (`initialize`)
    /// may take before this server is considered failed and enters the
    /// respawn loop. Falls back to `security.default_handshake_timeout_secs`
    /// when unset. Useful for servers with a slow cold start (e.g. `npx`
    /// resolving/downloading a package on first run). 0 = no timeout.
    pub handshake_timeout_secs: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoleConfig {
    /// Tool patterns this role can access (glob syntax)
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// Tool patterns this role cannot access
    #[serde(default)]
    pub blocked_tools: Vec<String>,
    /// Optional resource URI/FQN patterns this role can access (glob syntax).
    /// When empty, falls back to full-server wildcard tool grants (`*`, `*/*`, `<server>/*`).
    #[serde(default)]
    pub allowed_resources: Vec<String>,
    /// Optional resource URI/FQN patterns this role cannot access (glob syntax).
    #[serde(default)]
    pub blocked_resources: Vec<String>,
    /// Optional prompt name/FQN patterns this role can access (glob syntax).
    /// When empty, falls back to full-server wildcard tool grants (`*`, `*/*`, `<server>/*`).
    #[serde(default)]
    pub allowed_prompts: Vec<String>,
    /// Optional prompt name/FQN patterns this role cannot access (glob syntax).
    #[serde(default)]
    pub blocked_prompts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum RouterStrategy {
    Semantic,
    Keyword,
    Passthrough,
}

/// Router mode controls how tools/list behaves
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum RouterMode {
    /// Expose 3 gateway meta-tools — works with ALL standard MCP clients
    MetaTool,
    /// Return all real tools directly — no routing indirection
    Passthrough,
    /// Use _mcplex_query param extension — requires custom client (deprecated)
    Legacy,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum TransportType {
    Stdio,
    #[serde(rename = "streamable-http")]
    StreamableHttp,
    #[default]
    Auto,
}

// Defaults
fn default_listen() -> String {
    "127.0.0.1:3100".to_string()
}
fn default_server_name() -> String {
    "mcplex".to_string()
}
fn default_true() -> bool {
    true
}
fn default_strategy() -> RouterStrategy {
    RouterStrategy::Keyword
}
fn default_mode() -> RouterMode {
    RouterMode::MetaTool
}
fn default_top_k() -> usize {
    5
}
fn default_threshold() -> f32 {
    0.3
}
fn default_audit_path() -> String {
    "./logs/audit.jsonl".to_string()
}
fn default_max_log_size() -> u64 {
    100
}
fn default_cache_ttl() -> u64 {
    300
}
fn default_cache_max() -> usize {
    1000
}
fn default_cb_max_crashes() -> usize {
    5
}
fn default_cb_window_secs() -> u64 {
    60
}
fn default_request_timeout() -> u64 {
    30
}
fn default_handshake_timeout() -> u64 {
    30
}
fn default_agentlens_url() -> String {
    "http://127.0.0.1:3000/api/ingest".to_string()
}
fn default_agentlens_session() -> String {
    "MCPlex Gateway".to_string()
}

/// Optional integration with AgentLens observability platform.
/// When enabled, MCPlex forwards tool call events to AgentLens for
/// visualization in the timeline replay UI. MCPlex works perfectly
/// without this — it is entirely opt-in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentLensConfig {
    /// Enable the AgentLens bridge (default: false)
    #[serde(default)]
    pub enabled: bool,
    /// AgentLens ingest API URL
    #[serde(default = "default_agentlens_url")]
    pub url: String,
    /// Optional Bearer API key for AgentLens /api/ingest (falls back to AGENTLENS_API_KEY env var)
    #[serde(default)]
    pub api_key: Option<String>,
    /// Session name to use in AgentLens (identifies this gateway)
    #[serde(default = "default_agentlens_session")]
    pub session_name: String,
    /// Forward tool call events
    #[serde(default = "default_true")]
    pub forward_tool_calls: bool,
    /// Forward security events (RBAC blocks, rate limit hits)
    #[serde(default = "default_true")]
    pub forward_security_events: bool,
    /// Forward cache hit/miss events (noisy — default false)
    #[serde(default)]
    pub forward_cache_events: bool,
}

impl Default for AgentLensConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: default_agentlens_url(),
            api_key: None,
            session_name: default_agentlens_session(),
            forward_tool_calls: true,
            forward_security_events: true,
            forward_cache_events: false,
        }
    }
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ttl_seconds: default_cache_ttl(),
            max_entries: default_cache_max(),
            patterns: vec![],
        }
    }
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            strategy: default_strategy(),
            mode: default_mode(),
            top_k: default_top_k(),
            cache_embeddings: true,
            similarity_threshold: default_threshold(),
        }
    }
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            enable_rbac: false,
            enable_audit_log: false,
            audit_log_path: default_audit_path(),
            max_log_size_mb: default_max_log_size(),
            circuit_breaker_max_crashes: default_cb_max_crashes(),
            circuit_breaker_window_secs: default_cb_window_secs(),
            request_timeout_secs: default_request_timeout(),
            default_handshake_timeout_secs: default_handshake_timeout(),
        }
    }
}

/// Load configuration from a TOML file
pub fn load_config(path: &str) -> anyhow::Result<AppConfig> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| anyhow::anyhow!("Failed to read config file '{}': {}", path, e))?;

    // Expand environment variables in the config
    let expanded = expand_env_vars(&content);

    let config: AppConfig = toml::from_str(&expanded)
        .map_err(|e| anyhow::anyhow!("Failed to parse config file '{}': {}", path, e))?;

    validate_config(&config)?;

    Ok(config)
}

/// Escape special characters when substituting an env var into a TOML basic string.
/// Prevents TOML injection (quotes, newlines) and preserves Windows backslashes.
fn escape_toml_basic_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                escaped.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => escaped.push(c),
        }
    }
    escaped
}

/// Expand ${ENV_VAR} references in config strings.
///
/// Uses a single-pass cursor approach to prevent infinite loops:
/// the old `while let` loop would loop forever if an env var's
/// resolved value itself contained `${`.
fn expand_env_vars(content: &str) -> String {
    let mut result = String::with_capacity(content.len());
    let mut cursor = 0;
    let bytes = content.as_bytes();

    while cursor < bytes.len() {
        // Look for the next '${' starting at cursor
        if let Some(rel_start) = content[cursor..].find("${") {
            let abs_start = cursor + rel_start;
            // Look for the closing '}' after '${'
            if let Some(rel_end) = content[abs_start + 2..].find('}') {
                let abs_end = abs_start + 2 + rel_end;
                let var_name = &content[abs_start + 2..abs_end];
                let value = std::env::var(var_name).unwrap_or_default();
                let safe_value = escape_toml_basic_string(&value);
                // Append everything before '${' plus the escaped resolved value
                result.push_str(&content[cursor..abs_start]);
                result.push_str(&safe_value);
                cursor = abs_end + 1; // skip past '}'
            } else {
                // No closing '}' — append remainder as-is
                result.push_str(&content[cursor..]);
                return result;
            }
        } else {
            // No more '${' — append remainder
            result.push_str(&content[cursor..]);
            return result;
        }
    }
    result
}

/// Validate configuration for logical errors
fn validate_config(config: &AppConfig) -> anyhow::Result<()> {
    if config.servers.is_empty() {
        warn!("⚠️  No MCP servers configured — gateway will have no tools available");
    }

    for server in &config.servers {
        if server.command.is_none() && server.url.is_none() {
            anyhow::bail!(
                "Server '{}' must have either 'command' (for stdio) or 'url' (for HTTP) configured",
                server.name
            );
        }
        if server.command.is_some() && server.url.is_some() {
            warn!(
                "Server '{}' has both 'command' and 'url' — 'url' will take precedence",
                server.name
            );
        }
    }

    if config.router.top_k == 0 {
        anyhow::bail!("router.top_k must be at least 1");
    }

    if config.router.similarity_threshold < 0.0 || config.router.similarity_threshold > 1.0 {
        anyhow::bail!("router.similarity_threshold must be between 0.0 and 1.0");
    }

    // An api_key/dashboard_api_key set to "${SOME_UNSET_ENV_VAR}" expands to an
    // empty string rather than None — silently turning "auth required" into
    // "auth is a no-op" (an empty bearer token would match). Treat that as a
    // hard config error rather than a silent bypass.
    if config
        .gateway
        .api_key
        .as_deref()
        .is_some_and(|s| s.trim().is_empty())
    {
        anyhow::bail!(
            "gateway.api_key resolved to an empty or whitespace-only string - check that its ${{ENV_VAR}} is set"
        );
    }
    if config
        .gateway
        .dashboard_api_key
        .as_deref()
        .is_some_and(|s| s.trim().is_empty())
    {
        anyhow::bail!(
            "gateway.dashboard_api_key resolved to an empty or whitespace-only string - check that its ${{ENV_VAR}} is set"
        );
    }
    for (key, cfg) in &config.api_keys {
        if key.trim().is_empty() {
            anyhow::bail!(
                "api_keys contains an empty or whitespace-only key - check its ${{ENV_VAR}} is set"
            );
        }
        if cfg.role.trim().is_empty() {
            anyhow::bail!(
                "api_keys.\"{}\".role must not be empty or whitespace-only",
                key
            );
        }
    }
    if config.gateway.require_auth == Some(false)
        && (config.gateway.api_key.is_some()
            || !config.api_keys.is_empty()
            || config.security.enable_rbac)
    {
        anyhow::bail!(
            "gateway.require_auth cannot be false while gateway.api_key, api_keys, or security.enable_rbac is configured"
        );
    }

    // RBAC only has an effect when the gateway can determine a caller's role,
    // which requires api_key/api_keys auth. Without it, is_tool_allowed()
    // correctly denies every call by default (see SecurityEngine) — but that
    // makes RBAC-enabled-with-no-auth look like "the gateway rejects
    // everything" rather than a misconfiguration, so warn loudly at startup.
    if config.security.enable_rbac && config.gateway.api_key.is_none() && config.api_keys.is_empty()
    {
        warn!(
            "⚠️  security.enable_rbac is true but no gateway.api_key/api_keys are configured — \
             every tool call will be denied by default since no caller role can be established. \
             Configure api_key/api_keys, or disable RBAC."
        );
    }

    Ok(())
}

fn file_name_matches(candidate: &std::ffi::OsStr, expected: &std::ffi::OsStr) -> bool {
    #[cfg(windows)]
    {
        candidate
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        candidate == expected
    }
}

/// Return true only when a filesystem notify event targets `expected_file_name`.
/// Prevents sibling files in the same directory (such as `audit.jsonl` or logs)
/// from triggering spurious config reloads or infinite reload loops.
fn event_matches_config_file(
    event: &notify::Event,
    expected_file_name: Option<&std::ffi::OsStr>,
) -> bool {
    use notify::EventKind;

    if !matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_)) {
        return false;
    }

    let Some(target_name) = expected_file_name else {
        return false;
    };

    event.paths.iter().any(|p| {
        p.file_name()
            .is_some_and(|name| file_name_matches(name, target_name))
    })
}

/// Watch configuration file for changes and hot-reload
pub async fn watch_config(config_path: &str, state: Arc<crate::AppState>) -> anyhow::Result<()> {
    use notify::{Event, RecursiveMode, Watcher};
    use std::time::Duration;

    let path = Path::new(config_path);
    let expected_file_name = path.file_name().map(|n| n.to_os_string());
    let watch_dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };

    let (tx, rx) = std::sync::mpsc::channel();
    let expected_for_cb = expected_file_name.clone();
    let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
        if let Ok(event) = res {
            if event_matches_config_file(&event, expected_for_cb.as_deref()) {
                let _ = tx.send(());
            }
        }
    })?;

    watcher.watch(watch_dir, RecursiveMode::NonRecursive)?;

    let config_path = config_path.to_string();

    // Move to async context
    tokio::task::spawn_blocking(move || {
        let _watcher = watcher; // Keep watcher alive
        loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(()) => {
                    // Debounce: wait a bit for file writes to complete
                    std::thread::sleep(Duration::from_millis(200));
                    // Drain any additional events
                    while rx.try_recv().is_ok() {}

                    info!("🔄 Config file changed, reloading...");
                    match load_config(&config_path) {
                        Ok(new_config) => {
                            let state = state.clone();
                            let new_config_clone = new_config.clone();

                            // Use a runtime handle to update state
                            let rt = tokio::runtime::Handle::current();
                            rt.block_on(async {
                                // Update config
                                *state.config.write().await = new_config_clone.clone();

                                // Update fail-closed session auth latches
                                new_config_clone.update_auth_session_latches(
                                    &state.auth_ever_enabled,
                                    &state.dashboard_auth_ever_enabled,
                                );

                                // Update security engine
                                *state.security.write().await =
                                    crate::security::SecurityEngine::new(&new_config_clone);

                                // Update router
                                *state.router.write().await =
                                    crate::router::create_router(&new_config_clone);

                                // Update rate limiter dynamically so hot-reload changes apply immediately
                                state
                                    .rate_limiter
                                    .set_rps(new_config_clone.gateway.rate_limit_rps);

                                info!("✅ Configuration reloaded successfully");
                                info!("   Servers: {}", new_config_clone.servers.len());
                                info!("   Router: {:?}", new_config_clone.router.strategy);
                            });
                        }
                        Err(e) => {
                            error!(
                                "❌ Failed to reload config: {} — keeping previous config",
                                e
                            );
                        }
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    })
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression test for GitHub issue #20: the handshake timeout must be
    /// independently configurable per-server, and default to 30s globally,
    /// distinct from the steady-state `request_timeout_secs`.
    #[test]
    fn handshake_timeout_defaults_and_per_server_override_parse() {
        let toml_str = r#"
            [gateway]

            [security]
            request_timeout_secs = 15
            default_handshake_timeout_secs = 45

            [[servers]]
            name = "slow-npx-server"
            command = "npx"
            handshake_timeout_secs = 90

            [[servers]]
            name = "fast-server"
            command = "some-binary"
        "#;

        let config: AppConfig = toml::from_str(toml_str).expect("config must parse");

        assert_eq!(config.security.request_timeout_secs, 15);
        assert_eq!(config.security.default_handshake_timeout_secs, 45);
        assert_eq!(
            config.servers[0].handshake_timeout_secs,
            Some(90),
            "per-server override must be honored"
        );
        assert_eq!(
            config.servers[1].handshake_timeout_secs, None,
            "server without an override must fall back to the global default at use-site"
        );
    }

    #[test]
    fn security_config_defaults_handshake_timeout_to_30s() {
        let config: AppConfig =
            toml::from_str("[gateway]\n").expect("minimal config with defaults must parse");
        assert_eq!(config.security.default_handshake_timeout_secs, 30);
        assert_eq!(config.security.request_timeout_secs, 30);
    }

    #[test]
    fn empty_expanded_api_key_is_rejected() {
        let mut config: AppConfig =
            toml::from_str("[gateway]\n").expect("minimal config with defaults must parse");
        config.gateway.api_key = Some(String::new());
        assert!(validate_config(&config).is_err());
    }

    #[test]
    fn empty_expanded_dashboard_api_key_is_rejected() {
        let mut config: AppConfig =
            toml::from_str("[gateway]\n").expect("minimal config with defaults must parse");
        config.gateway.dashboard_api_key = Some(String::new());
        assert!(validate_config(&config).is_err());
    }

    #[test]
    fn env_var_expansion_escapes_toml_special_chars() {
        let var_name = "MCPLEX_TEST_ESCAPE_VAR";
        let payload = "secret\"value\\\n[evil]\nkey = \"injected\"";
        std::env::set_var(var_name, payload);
        let template = format!("[gateway]\napi_key = \"${{{}}}\"\n", var_name);
        let expanded = expand_env_vars(&template);
        std::env::remove_var(var_name);

        let parsed: AppConfig = toml::from_str(&expanded).expect("escaped TOML must parse");
        assert_eq!(parsed.gateway.api_key.as_deref(), Some(payload));
        assert!(parsed.servers.is_empty());
    }

    #[test]
    fn watch_config_filter_ignores_sibling_files_and_matches_target() {
        use notify::event::{AccessKind, CreateKind, DataChange, ModifyKind, RenameMode};
        use notify::{Event, EventKind};
        use std::ffi::OsStr;
        use std::path::PathBuf;

        let target = Some(OsStr::new("mcplex.toml"));

        // Direct modify of mcplex.toml should trigger reload
        let modify_target = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/etc/mcplex/mcplex.toml"));
        assert!(event_matches_config_file(&modify_target, target));

        // Atomic editor save (rename temp -> mcplex.toml) should trigger reload
        let atomic_save = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
            .add_path(PathBuf::from("/etc/mcplex/.mcplex.toml.tmp"))
            .add_path(PathBuf::from("/etc/mcplex/mcplex.toml"));
        assert!(event_matches_config_file(&atomic_save, target));

        // Create of mcplex.toml should trigger reload
        let create_target = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("./mcplex.toml"));
        assert!(event_matches_config_file(&create_target, target));

        // Sibling files in the same directory (e.g. audit.jsonl or logs) must NOT trigger reload
        let modify_audit = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/etc/mcplex/audit.jsonl"));
        assert!(!event_matches_config_file(&modify_audit, target));

        let create_backup = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/etc/mcplex/mcplex.toml.bak"));
        assert!(!event_matches_config_file(&create_backup, target));

        // Non-modify/create events (e.g. Access) must NOT trigger reload
        let access_target = Event::new(EventKind::Access(AccessKind::Any))
            .add_path(PathBuf::from("/etc/mcplex/mcplex.toml"));
        assert!(!event_matches_config_file(&access_target, target));
    }

    #[test]
    fn agentlens_config_api_key_is_optional() {
        let default_cfg: AppConfig = toml::from_str("[gateway]\n").expect("default parses");
        assert_eq!(default_cfg.agentlens.api_key, None);

        let with_key: AppConfig = toml::from_str(
            r#"
            [gateway]
            [agentlens]
            enabled = true
            url = "http://127.0.0.1:3000/api/ingest"
            api_key = "al-secret-key"
            "#,
        )
        .expect("agentlens with api_key parses");
        assert!(with_key.agentlens.enabled);
        assert_eq!(with_key.agentlens.api_key.as_deref(), Some("al-secret-key"));
    }

    #[test]
    fn whitespace_only_api_keys_and_contradictory_require_auth_are_rejected() {
        let mut cfg: AppConfig = toml::from_str("[gateway]\n").expect("minimal config");
        cfg.gateway.api_key = Some("   \t  ".to_string());
        assert!(validate_config(&cfg).is_err());

        let mut dash_cfg: AppConfig = toml::from_str("[gateway]\n").expect("minimal config");
        dash_cfg.gateway.dashboard_api_key = Some("   ".to_string());
        assert!(validate_config(&dash_cfg).is_err());

        let mut key_cfg: AppConfig = toml::from_str("[gateway]\n").expect("minimal config");
        key_cfg.api_keys.insert(
            "   ".to_string(),
            ApiKeyConfig {
                role: "developer".to_string(),
                description: String::new(),
                enabled: true,
            },
        );
        assert!(validate_config(&key_cfg).is_err());

        let mut role_cfg: AppConfig = toml::from_str("[gateway]\n").expect("minimal config");
        role_cfg.api_keys.insert(
            "sk-valid".to_string(),
            ApiKeyConfig {
                role: "   ".to_string(),
                description: String::new(),
                enabled: true,
            },
        );
        assert!(validate_config(&role_cfg).is_err());

        let mut conflict_cfg: AppConfig = toml::from_str("[gateway]\nrequire_auth = false\n")
            .expect("require_auth = false parses");
        assert!(validate_config(&conflict_cfg).is_ok());
        conflict_cfg.api_keys.insert(
            "sk-valid".to_string(),
            ApiKeyConfig {
                role: "developer".to_string(),
                description: String::new(),
                enabled: false,
            },
        );
        assert!(validate_config(&conflict_cfg).is_err());
    }

    #[test]
    fn reloaded_config_latches_stay_fail_closed_until_explicit_false() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let gw_latch = AtomicBool::new(false);
        let dash_latch = AtomicBool::new(false);

        // 1. Unauthenticated default config leaves latches false
        let open_cfg: AppConfig = toml::from_str("[gateway]\n").expect("minimal config");
        open_cfg.update_auth_session_latches(&gw_latch, &dash_latch);
        assert!(!gw_latch.load(Ordering::SeqCst));
        assert!(!dash_latch.load(Ordering::SeqCst));

        // 2. Enabling a managed key + dashboard key latches both true
        let mut authed_cfg = open_cfg.clone();
        authed_cfg.api_keys.insert(
            "sk-1".to_string(),
            ApiKeyConfig {
                role: "developer".to_string(),
                description: String::new(),
                enabled: true,
            },
        );
        authed_cfg.gateway.dashboard_api_key = Some("dash-key".to_string());
        authed_cfg.update_auth_session_latches(&gw_latch, &dash_latch);
        assert!(gw_latch.load(Ordering::SeqCst));
        assert!(dash_latch.load(Ordering::SeqCst));

        // 3. Reloading a config with keys deleted (require_auth = None) MUST NOT clear latches
        open_cfg.update_auth_session_latches(&gw_latch, &dash_latch);
        assert!(
            gw_latch.load(Ordering::SeqCst),
            "require_auth = None reload must keep gateway auth latch fail-closed"
        );
        assert!(
            dash_latch.load(Ordering::SeqCst),
            "reload without dashboard_api_key must keep dashboard auth latch fail-closed"
        );

        // 4. Only explicit gateway.require_auth = Some(false) clears the gateway latch
        let mut explicit_off = open_cfg;
        explicit_off.gateway.require_auth = Some(false);
        explicit_off.update_auth_session_latches(&gw_latch, &dash_latch);
        assert!(!gw_latch.load(Ordering::SeqCst));
        assert!(dash_latch.load(Ordering::SeqCst));
    }
}
