// MCPlex — Allowlist/Blocklist Engine
// Per-server tool filtering based on configuration

use crate::config::ServerConfig;

/// Engine for enforcing tool allow/block lists per server
pub struct AllowlistEngine {
    rules: Vec<ServerToolRule>,
}

struct ServerToolRule {
    server_name: String,
    allowed_roles: Vec<String>,
    allowed_tools: Vec<String>,
    blocked_tools: Vec<String>,
}

impl AllowlistEngine {
    pub fn new(servers: &[ServerConfig]) -> Self {
        let rules = servers
            .iter()
            .map(|s| ServerToolRule {
                server_name: s.name.clone(),
                allowed_roles: s.allowed_roles.clone(),
                allowed_tools: s.allowed_tools.clone(),
                blocked_tools: s.blocked_tools.clone(),
            })
            .collect();

        Self { rules }
    }

    /// Check if a tool is allowed by the allowlist/blocklist rules
    #[cfg(test)]
    pub fn is_allowed(&self, tool_fqn: &str) -> bool {
        self.is_allowed_for_role(tool_fqn, None, false)
    }

    /// Check if `role` satisfies per-server `allowed_roles` for `server_name`.
    pub fn is_server_role_allowed(
        &self,
        server_name: &str,
        role: Option<&str>,
        rbac_enabled: bool,
    ) -> bool {
        if !rbac_enabled {
            return true;
        }
        for rule in &self.rules {
            if rule.server_name == server_name && !rule.allowed_roles.is_empty() {
                match role {
                    Some(r) if rule.allowed_roles.iter().any(|allowed| allowed == r) => {}
                    _ => return false,
                }
            }
        }
        true
    }

    /// Check if a tool is allowed by the allowlist/blocklist and per-server allowed_roles rules
    pub fn is_allowed_for_role(
        &self,
        tool_fqn: &str,
        role: Option<&str>,
        rbac_enabled: bool,
    ) -> bool {
        // Parse the FQN into server/tool parts
        let (server, tool) = if let Some(pos) = tool_fqn.find('/') {
            (&tool_fqn[..pos], &tool_fqn[pos + 1..])
        } else {
            // If no server prefix, check tool name against all rules
            ("", tool_fqn)
        };

        for rule in &self.rules {
            // Only check rules for the matching server
            if !server.is_empty() && rule.server_name != server {
                continue;
            }

            // Enforce per-server allowed_roles when RBAC is enabled and the server matches
            if rbac_enabled && !server.is_empty() && !rule.allowed_roles.is_empty() {
                match role {
                    Some(r) if rule.allowed_roles.iter().any(|allowed| allowed == r) => {}
                    _ => return false,
                }
            }

            // Check blocklist first (takes precedence)
            for pattern in &rule.blocked_tools {
                if glob_match(pattern, tool) || glob_match(pattern, tool_fqn) {
                    return false;
                }
            }

            // If allowlist is defined, tool must match at least one pattern
            if !rule.allowed_tools.is_empty() {
                let allowed = rule
                    .allowed_tools
                    .iter()
                    .any(|pattern| glob_match(pattern, tool) || glob_match(pattern, tool_fqn));
                if !allowed && (server == rule.server_name || server.is_empty()) {
                    return false;
                }
            }
        }

        true
    }
}

// v0.4.0: Use shared glob_match from util.rs (was duplicated in rbac.rs and allowlist.rs)
use crate::util::glob_match;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;
    use std::collections::HashMap;

    #[test]
    fn test_allowlist_blocks_dangerous_tools() {
        let servers = vec![ServerConfig {
            name: "database".to_string(),
            command: None,
            args: vec![],
            url: Some("http://localhost:8080".to_string()),
            transport: crate::config::TransportType::Auto,
            env: HashMap::new(),
            allowed_roles: vec![],
            blocked_tools: vec!["drop_*".to_string(), "delete_*".to_string()],
            allowed_tools: vec![],
            enabled: true,
            handshake_timeout_secs: None,
        }];

        let engine = AllowlistEngine::new(&servers);

        assert!(engine.is_allowed("database/query_users"));
        assert!(engine.is_allowed("database/insert_record"));
        assert!(!engine.is_allowed("database/drop_table"));
        assert!(!engine.is_allowed("database/delete_all"));
    }

    #[test]
    fn test_allowlist_only_permits_listed() {
        let servers = vec![ServerConfig {
            name: "github".to_string(),
            command: None,
            args: vec![],
            url: Some("http://localhost:8081".to_string()),
            transport: crate::config::TransportType::Auto,
            env: HashMap::new(),
            allowed_roles: vec![],
            blocked_tools: vec![],
            allowed_tools: vec!["list_*".to_string(), "get_*".to_string()],
            enabled: true,
            handshake_timeout_secs: None,
        }];

        let engine = AllowlistEngine::new(&servers);

        assert!(engine.is_allowed("github/list_repos"));
        assert!(engine.is_allowed("github/get_issue"));
        assert!(!engine.is_allowed("github/delete_repo"));
        assert!(!engine.is_allowed("github/create_issue"));
    }

    #[test]
    fn test_server_allowed_roles_enforced_when_rbac_enabled() {
        let servers = vec![ServerConfig {
            name: "slack".to_string(),
            command: None,
            args: vec![],
            url: Some("http://localhost:8082".to_string()),
            transport: crate::config::TransportType::Auto,
            env: HashMap::new(),
            allowed_roles: vec!["admin".to_string()],
            blocked_tools: vec![],
            allowed_tools: vec![],
            enabled: true,
            handshake_timeout_secs: None,
        }];

        let engine = AllowlistEngine::new(&servers);

        assert!(engine.is_allowed_for_role("slack/send_message", Some("admin"), true));
        assert!(!engine.is_allowed_for_role("slack/send_message", Some("developer"), true));
        assert!(!engine.is_allowed_for_role("slack/send_message", None, true));
        // When RBAC is disabled, allowed_roles is not enforced
        assert!(engine.is_allowed_for_role("slack/send_message", None, false));
    }
}
