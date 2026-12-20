// MCPlex — AgentLens Bridge
// Optional, non-blocking forwarder that sends tool call events to AgentLens
// for visualization in the timeline replay UI.
//
// This module is entirely opt-in. If [agentlens] is missing from the config
// or enabled=false, the bridge is never instantiated and MCPlex works exactly
// as it always has — zero overhead, zero coupling.

use crate::config::AgentLensConfig;
use serde_json::json;
use std::sync::Arc;
use tracing::{debug, info};
use uuid::Uuid;

/// Non-blocking forwarder that sends events to AgentLens.
/// All HTTP calls are fire-and-forget on a background task —
/// they never block the gateway's critical path.
pub struct AgentLensBridge {
    config: AgentLensConfig,
    api_key: Option<String>,
    client: reqwest::Client,
    session_id: String,
}

impl AgentLensBridge {
    /// Create a new bridge. Returns None if the config is disabled.
    pub fn new(config: &AgentLensConfig) -> Option<Arc<Self>> {
        if !config.enabled {
            return None;
        }

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .ok()?;

        let session_id = Uuid::new_v4().to_string();
        let env_api_key = std::env::var("AGENTLENS_API_KEY").ok();
        let api_key = resolve_api_key(config.api_key.as_deref(), env_api_key.as_deref());

        info!(
            "🔗 AgentLens bridge enabled → forwarding events to {}",
            config.url
        );
        info!("   Session ID: {}", session_id);
        info!("   Session name: {}", config.session_name);
        if api_key.is_some() {
            info!("   Auth: Bearer API key configured");
        }

        Some(Arc::new(Self {
            config: config.clone(),
            api_key,
            client,
            session_id,
        }))
    }

    /// Forward a tool call event to AgentLens (fire-and-forget).
    pub fn forward_tool_call(
        self: &Arc<Self>,
        tool_name: &str,
        server_name: &str,
        duration_ms: u64,
        success: bool,
    ) {
        if !self.config.forward_tool_calls {
            return;
        }

        let payload = json!({
            "session_id": self.session_id,
            "session_name": self.config.session_name,
            "agent_name": format!("MCPlex/{}", server_name),
            "step_type": "mcp_invoke",
            "status": if success { "success" } else { "error" },
            "mcp_server": server_name,
            "mcp_tool": tool_name,
            "mcp_params": {},
            "duration_ms": duration_ms,
        });

        let client = self.client.clone();
        let url = self.config.url.clone();
        let api_key = self.api_key.clone();
        let tool_name_owned = tool_name.to_string();

        // Fire-and-forget: spawn a background task, don't await
        tokio::spawn(async move {
            match build_ingest_request(&client, &url, api_key.as_deref(), &payload)
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    debug!("🔗 AgentLens: forwarded tool_call {}", tool_name_owned);
                }
                Ok(resp) => {
                    debug!("🔗 AgentLens: forward returned status {}", resp.status());
                }
                Err(e) => {
                    // AgentLens might be offline - that's fine, don't spam logs
                    debug!("🔗 AgentLens: forward failed (offline?): {}", e);
                }
            }
        });
    }

    /// Forward a security event (RBAC block, rate limit) to AgentLens.
    pub fn forward_security_event(
        self: &Arc<Self>,
        event_type: &str,
        tool_name: &str,
        reason: &str,
    ) {
        if !self.config.forward_security_events {
            return;
        }

        let payload = json!({
            "session_id": self.session_id,
            "session_name": self.config.session_name,
            "agent_name": "MCPlex/Security",
            "step_type": "error",
            "status": "error",
            "error_message": format!("{}: {} ({})", event_type, tool_name, reason),
            "error_type": event_type,
            "duration_ms": 0,
        });

        let client = self.client.clone();
        let url = self.config.url.clone();
        let api_key = self.api_key.clone();

        tokio::spawn(async move {
            let _ = build_ingest_request(&client, &url, api_key.as_deref(), &payload)
                .send()
                .await;
        });
    }

    /// Forward a routing/discovery event to AgentLens.
    pub fn forward_routing_event(
        self: &Arc<Self>,
        query: &str,
        total_tools: usize,
        selected_tools: usize,
    ) {
        let payload = json!({
            "session_id": self.session_id,
            "session_name": self.config.session_name,
            "agent_name": "MCPlex/Router",
            "step_type": "decision",
            "decision_reason": format!(
                "Routing query '{}': {} → {} tools (saved {} tool definitions)",
                query,
                total_tools,
                selected_tools,
                total_tools.saturating_sub(selected_tools)
            ),
            "duration_ms": 0,
        });

        let client = self.client.clone();
        let url = self.config.url.clone();
        let api_key = self.api_key.clone();

        tokio::spawn(async move {
            let _ = build_ingest_request(&client, &url, api_key.as_deref(), &payload)
                .send()
                .await;
        });
    }
}

/// Resolve the AgentLens API key from explicit config first, then AGENTLENS_API_KEY env fallback.
fn resolve_api_key(config_key: Option<&str>, env_key: Option<&str>) -> Option<String> {
    config_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env_key.map(str::trim).filter(|s| !s.is_empty()))
        .map(str::to_string)
}

/// Build an AgentLens `/api/ingest` POST request with optional `Authorization: Bearer <key>`.
fn build_ingest_request(
    client: &reqwest::Client,
    url: &str,
    api_key: Option<&str>,
    payload: &serde_json::Value,
) -> reqwest::RequestBuilder {
    let req = client.post(url).json(payload);
    match api_key {
        Some(key) if !key.is_empty() => req.bearer_auth(key),
        _ => req,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_api_key_precedence_and_fallback() {
        assert_eq!(
            resolve_api_key(Some("cfg-key"), Some("env-key")),
            Some("cfg-key".to_string())
        );
        assert_eq!(
            resolve_api_key(None, Some("env-key")),
            Some("env-key".to_string())
        );
        assert_eq!(
            resolve_api_key(Some("   "), Some("env-key")),
            Some("env-key".to_string())
        );
        assert_eq!(resolve_api_key(None, None), None);
        assert_eq!(resolve_api_key(Some(""), Some("")), None);
    }

    #[test]
    fn test_build_ingest_request_attaches_bearer_header_when_configured() {
        let client = reqwest::Client::new();
        let payload = json!({ "step_type": "mcp_invoke" });

        let authed = build_ingest_request(
            &client,
            "http://127.0.0.1:3000/api/ingest",
            Some("al-secret-token"),
            &payload,
        )
        .build()
        .expect("build authed request");
        assert_eq!(
            authed
                .headers()
                .get(reqwest::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer al-secret-token")
        );

        let unauthed =
            build_ingest_request(&client, "http://127.0.0.1:3000/api/ingest", None, &payload)
                .build()
                .expect("build unauthed request");
        assert!(unauthed
            .headers()
            .get(reqwest::header::AUTHORIZATION)
            .is_none());
    }
}
