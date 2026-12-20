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

    /// Check if a role has server-wide access to resources or prompts on `server_name`.
    /// Only full-server wildcards (`*`, `*/*`, `<server>/*`) or an empty `allowed_tools`
    /// list grant server-wide access. Narrow tool patterns such as `*/list_*` or
    /// `fs/read_file` do NOT grant server-wide resource or prompt access.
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
        let server_wildcard = format!("{}/*", server_name);
        role_config
            .allowed_tools
            .iter()
            .any(|pattern| pattern == "*" || pattern == "*/*" || pattern == &server_wildcard)
    }

    /// Check if a role is allowed to access a resource on `server_name`.
    /// Evaluates `blocked_resources` and `allowed_resources` first; when
    /// `allowed_resources` is empty, falls back to `is_server_allowed`.
    pub fn is_resource_allowed(&self, role: &str, server_name: &str, fqn: &str) -> bool {
        let Some(role_config) = self.roles.get(role) else {
            return false;
        };
        let server_prefix = format!("{}/", server_name);
        let bare = fqn.strip_prefix(&server_prefix).unwrap_or(fqn);

        for pattern in &role_config.blocked_resources {
            if glob_match(pattern, fqn) || glob_match(pattern, bare) {
                return false;
            }
        }
        for pattern in &role_config.blocked_tools {
            if glob_match(pattern, fqn) || glob_match(pattern, &server_prefix) {
                return false;
            }
        }

        if !role_config.allowed_resources.is_empty() {
            return role_config
                .allowed_resources
                .iter()
                .any(|pattern| glob_match(pattern, fqn) || glob_match(pattern, bare));
        }

        self.is_server_allowed(role, server_name, fqn)
    }

    /// Check if a role is allowed to access a prompt on `server_name`.
    /// Evaluates `blocked_prompts` and `allowed_prompts` first; when
    /// `allowed_prompts` is empty, falls back to `is_server_allowed`.
    pub fn is_prompt_allowed(&self, role: &str, server_name: &str, fqn: &str) -> bool {
        let Some(role_config) = self.roles.get(role) else {
            return false;
        };
        let server_prefix = format!("{}/", server_name);
        let bare = fqn.strip_prefix(&server_prefix).unwrap_or(fqn);

        for pattern in &role_config.blocked_prompts {
            if glob_match(pattern, fqn) || glob_match(pattern, bare) {
                return false;
            }
        }
        for pattern in &role_config.blocked_tools {
            if glob_match(pattern, fqn) || glob_match(pattern, &server_prefix) {
                return false;
            }
        }

        if !role_config.allowed_prompts.is_empty() {
            return role_config
                .allowed_prompts
                .iter()
                .any(|pattern| glob_match(pattern, fqn) || glob_match(pattern, bare));
        }

        self.is_server_allowed(role, server_name, fqn)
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
                ..Default::default()
            },
        );
        roles.insert(
            "admin".to_string(),
            RoleConfig {
                allowed_tools: vec!["*".to_string()],
                blocked_tools: vec![],
                ..Default::default()
            },
        );
        roles.insert(
            "readonly".to_string(),
            RoleConfig {
                allowed_tools: vec!["*/list_*".to_string(), "*/get_*".to_string()],
                blocked_tools: vec!["*/delete_*".to_string()],
                ..Default::default()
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

    #[test]
    fn test_restricted_tool_wildcard_denied_server_wide_resources_and_prompts() {
        let mut roles = HashMap::new();
        roles.insert(
            "readonly".to_string(),
            RoleConfig {
                allowed_tools: vec!["*/list_*".to_string(), "fs/read_file".to_string()],
                ..Default::default()
            },
        );
        roles.insert(
            "fs_full".to_string(),
            RoleConfig {
                allowed_tools: vec!["fs/*".to_string()],
                ..Default::default()
            },
        );
        roles.insert(
            "admin".to_string(),
            RoleConfig {
                allowed_tools: vec!["*".to_string()],
                ..Default::default()
            },
        );
        roles.insert(
            "all_servers".to_string(),
            RoleConfig {
                allowed_tools: vec!["*/*".to_string()],
                ..Default::default()
            },
        );
        roles.insert(
            "docs_reader".to_string(),
            RoleConfig {
                allowed_tools: vec!["*/list_*".to_string()],
                allowed_resources: vec!["fs/file:///docs/*".to_string()],
                blocked_resources: vec!["fs/file:///docs/secret_*".to_string()],
                allowed_prompts: vec!["fs/public_*".to_string()],
                blocked_prompts: vec!["fs/public_admin_*".to_string()],
                ..Default::default()
            },
        );

        let engine = RbacEngine::new(&roles);

        // Readonly with */list_* and fs/read_file must NOT get server-wide resource/prompt access
        assert!(!engine.is_server_allowed("readonly", "fs", "fs/secret://fs/admin_keys"));
        assert!(!engine.is_server_allowed("readonly", "fs", "fs/secret://fs/list_keys"));
        assert!(!engine.is_resource_allowed("readonly", "fs", "fs/secret://fs/admin_keys"));
        assert!(!engine.is_resource_allowed("readonly", "fs", "fs/secret://fs/list_keys"));
        assert!(!engine.is_prompt_allowed("readonly", "fs", "fs/admin_audit_prompt"));
        assert!(!engine.is_prompt_allowed("readonly", "fs", "fs/list_secrets"));

        // Full-server role (fs/*) gets fs resources/prompts, but not other servers
        assert!(engine.is_server_allowed("fs_full", "fs", "fs/file:///readme.md"));
        assert!(engine.is_resource_allowed("fs_full", "fs", "fs/file:///readme.md"));
        assert!(engine.is_prompt_allowed("fs_full", "fs", "fs/summary_prompt"));
        assert!(!engine.is_server_allowed("fs_full", "db", "db/schema://users"));
        assert!(!engine.is_resource_allowed("fs_full", "db", "db/schema://users"));

        // Admin (*) and all_servers (*/*) get server-wide access
        assert!(engine.is_server_allowed("admin", "fs", "fs/secret://fs/admin_keys"));
        assert!(engine.is_resource_allowed("admin", "fs", "fs/secret://fs/admin_keys"));
        assert!(engine.is_prompt_allowed("admin", "fs", "fs/admin_audit_prompt"));
        assert!(engine.is_server_allowed("all_servers", "db", "db/schema://users"));

        // Explicit resource and prompt allowlists/blocklists take effect
        assert!(engine.is_resource_allowed("docs_reader", "fs", "fs/file:///docs/guide.md"));
        assert!(!engine.is_resource_allowed("docs_reader", "fs", "fs/file:///docs/secret_keys.md"));
        assert!(!engine.is_resource_allowed("docs_reader", "fs", "fs/secret://fs/admin_keys"));
        assert!(engine.is_prompt_allowed("docs_reader", "fs", "fs/public_welcome"));
        assert!(!engine.is_prompt_allowed("docs_reader", "fs", "fs/public_admin_reset"));
        assert!(!engine.is_prompt_allowed("docs_reader", "fs", "fs/admin_audit_prompt"));
    }
}
