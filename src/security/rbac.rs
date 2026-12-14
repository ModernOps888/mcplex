// MCPlex — Role-Based Access Control
// Maps roles to tool permissions using glob patterns

use crate::config::RoleConfig;
use std::collections::HashMap;

/// RBAC engine for tool access control
pub struct RbacEngine {
    roles: HashMap<String, RoleConfig>,
}

impl RbacEngine {
    pub fn new(roles: &HashMap<String, RoleConfig>) -> Self {
        Self {
            roles: roles.clone(),
        }
    }

    /// Check if a role is allowed to access a tool
    pub fn is_allowed(&self, role: &str, tool_fqn: &str) -> bool {
        if let Some(role_config) = self.roles.get(role) {
            // Check blocklist first (takes precedence)
            for pattern in &role_config.blocked_tools {
                if glob_match(pattern, tool_fqn) {
                    return false;
                }
            }

            // If allowlist is empty, allow everything
            if role_config.allowed_tools.is_empty() {
                return true;
            }

            // Check allowlist
            for pattern in &role_config.allowed_tools {
                if glob_match(pattern, tool_fqn) {
                    return true;
                }
            }

            false
        } else {
            // Unknown role — deny by default
            false
        }
    }

    /// Check if a role is allowed to access a resource or prompt on `server_name`.
    pub fn is_server_allowed(&self, role: &str, server_name: &str, fqn: &str) -> bool {
        let Some(role_config) = self.roles.get(role) else {
            return false;
        };
        for pattern in &role_config.blocked_tools {
            if glob_match(pattern, fqn) || glob_match(pattern, &format!("{}/", server_name)) {
                return false;
            }
        }
        if role_config.allowed_tools.is_empty() {
            return true;
        }
        let server_prefix = format!("{}/", server_name);
        role_config.allowed_tools.iter().any(|pattern| {
            pattern == "*"
                || pattern.starts_with("*/")
                || pattern.starts_with(&server_prefix)
                || glob_match(pattern, fqn)
        })
    }

    /// List all roles
    #[allow(dead_code)]
    pub fn list_roles(&self) -> Vec<String> {
        self.roles.keys().cloned().collect()
    }
}

// v0.4.0: Use shared glob_match from util.rs (was duplicated in rbac.rs and allowlist.rs)
use crate::util::glob_match;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_glob_match() {
        assert!(glob_match("*", "anything"));
        assert!(glob_match("github/*", "github/create_issue"));
        assert!(glob_match("github/*", "github/list_repos"));
        assert!(!glob_match("github/*", "slack/send_message"));
        assert!(glob_match("*/query_*", "database/query_users"));
        assert!(glob_match("?ello", "hello"));
        assert!(!glob_match("?ello", "jello_world"));
        assert!(glob_match("delete_*", "delete_users"));
        assert!(glob_match("delete_*", "delete_everything"));
    }

    #[test]
    fn test_rbac() {
        let mut roles = HashMap::new();
        roles.insert(
            "developer".to_string(),
            RoleConfig {
                allowed_tools: vec!["github/*".to_string(), "database/query_*".to_string()],
                blocked_tools: vec![],
            },
        );
        roles.insert(
            "admin".to_string(),
            RoleConfig {
                allowed_tools: vec!["*".to_string()],
                blocked_tools: vec![],
            },
        );
        roles.insert(
            "readonly".to_string(),
            RoleConfig {
                allowed_tools: vec!["*/list_*".to_string(), "*/get_*".to_string()],
                blocked_tools: vec!["*/delete_*".to_string()],
            },
        );

        let engine = RbacEngine::new(&roles);

        // Developer role
        assert!(engine.is_allowed("developer", "github/create_issue"));
        assert!(engine.is_allowed("developer", "database/query_users"));
        assert!(!engine.is_allowed("developer", "slack/send_message"));

        // Admin role
        assert!(engine.is_allowed("admin", "anything/at_all"));

        // Readonly role
        assert!(engine.is_allowed("readonly", "github/list_repos"));
        assert!(engine.is_allowed("readonly", "database/get_user"));
        assert!(!engine.is_allowed("readonly", "database/delete_user"));

        // Unknown role
        assert!(!engine.is_allowed("unknown", "anything"));
    }
}
