// MCPlex — Persistent Stdio Connection
// Long-lived child process with stdin/stdout multiplexing via JSON-RPC ID correlation
//
// Instead of spawning a fresh child per RPC call (which breaks MCP servers),
// this module maintains a single long-lived child process per stdio server.
// A background reader task correlates responses by JSON-RPC request ID,
// enabling concurrent multiplexed requests over a single connection.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::process::ChildStdin;
use tokio::sync::{oneshot, Mutex as AsyncMutex};
use tracing::{debug, error, info, warn};

use crate::config::ServerConfig;
use crate::protocol::multiplexer::DeathSender;

/// Outcome channel type: Ok(result_value) or Err(error_message)
type PendingResult = Result<serde_json::Value, String>;

/// A persistent, multiplexed connection to a stdio MCP server.
///
/// - Holds a long-lived child process with piped stdin/stdout.
/// - A background task reads JSON-RPC responses from stdout and
///   routes them to callers by correlating request IDs.
/// - Multiple concurrent requests are supported via atomic ID generation.
pub struct StdioConnection {
    writer: AsyncMutex<BufWriter<ChildStdin>>,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<PendingResult>>>>,
    next_id: AtomicI64,
    server_name: String,
    request_timeout: Duration,
    _reader_handle: tokio::task::JoinHandle<()>,
    _child_handle: tokio::task::JoinHandle<()>,
    _stderr_handle: Option<tokio::task::JoinHandle<()>>,
}

impl StdioConnection {
    /// Spawn a child process, perform the MCP handshake (`initialize` +
    /// `notifications/initialized`), and return the persistent connection
    /// along with the server's declared capabilities.
    ///
    /// The child process remains alive for the lifetime of this connection.
    /// On drop, the background tasks are detached and the child is reaped.
    ///
    /// `death_tx` is used to notify the dead-server monitor when this child exits.
    /// `request_timeout` bounds how long `send_request` waits for a correlated
    /// response before giving up (wired to `security.request_timeout_secs`).
    /// `handshake_timeout` bounds only the initial `initialize` call, and may
    /// be longer than `request_timeout` to tolerate slow cold starts (e.g.
    /// `npx` resolving/downloading a package on first run) without loosening
    /// the timeout used for every steady-state tool call afterward.
    pub async fn connect(
        config: &ServerConfig,
        death_tx: DeathSender,
        request_timeout: Duration,
        handshake_timeout: Duration,
    ) -> anyhow::Result<(Self, serde_json::Value)> {
        let command = config
            .command
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No command configured for server '{}'", config.name))?;

        info!(
            "🔌 Spawning stdio server '{}': {} {:?}",
            config.name, command, config.args
        );

        // Build command - treat `command` as the executable path (no split_whitespace).
        // On Windows, resolve bare commands (e.g. npx, npm, node, uvx, python) via
        // PATH + PATHEXT so .cmd/.exe launchers spawn cleanly without a shell.
        let resolved_command = resolve_stdio_command(command, &config.env);
        if resolved_command.as_os_str() != std::ffi::OsStr::new(command) {
            debug!(
                "Resolved stdio command '{}' -> '{}'",
                command,
                resolved_command.display()
            );
        }
        let mut cmd = tokio::process::Command::new(&resolved_command);
        cmd.args(&config.args);

        for (key, value) in &config.env {
            cmd.env(key, value);
        }

        cmd.stdin(std::process::Stdio::piped());
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        cmd.kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            anyhow::anyhow!(
                "Failed to spawn '{}' (command: '{}' {:?}): {}",
                config.name,
                command,
                config.args,
                e
            )
        })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("Failed to capture stdin for '{}'", config.name))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("Failed to capture stdout for '{}'", config.name))?;
        let stderr = child.stderr.take();

        let writer = AsyncMutex::new(BufWriter::new(stdin));
        let pending: Arc<Mutex<HashMap<i64, oneshot::Sender<PendingResult>>>> =
            Arc::new(Mutex::new(HashMap::new()));

        let server_name = config.name.clone();

        // Drain child stderr in the background so the OS pipe buffer never fills and deadlocks
        let _stderr_handle = stderr.map(|stderr| {
            let name_for_stderr = server_name.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(
                        server = %name_for_stderr,
                        stderr = %line,
                        "stdio server stderr"
                    );
                }
            })
        });

        // Start the background reader task
        let pending_for_reader = Arc::clone(&pending);
        let name_for_reader = server_name.clone();
        let _reader_handle = tokio::spawn(async move {
            reader_loop(stdout, pending_for_reader, name_for_reader).await;
        });

        // Start a task that reaps the child when it exits,
        // drains all pending requests with errors, and notifies
        // the dead-server monitor via the death channel
        let name_for_child = server_name.clone();
        let pending_for_child = Arc::clone(&pending);
        let _child_handle = tokio::spawn(async move {
            let status = child.wait().await;
            match status {
                Ok(s) => warn!("⚠️  Stdio server '{}' exited: {}", name_for_child, s),
                Err(e) => error!("❌ Stdio server '{}' wait error: {}", name_for_child, e),
            }
            // Drain all pending requests with an error
            if let Ok(mut map) = pending_for_child.lock() {
                let count = map.len();
                for (id, sender) in map.drain() {
                    let _ = sender.send(Err(format!(
                        "Server '{}' exited while request id={} was pending",
                        name_for_child, id
                    )));
                }
                if count > 0 {
                    warn!(
                        "⚠️  Drained {} pending requests for '{}'",
                        count, name_for_child
                    );
                }
            }
            // Notify the dead-server monitor so it can clean up
            // multiplexer state and optionally attempt respawn
            let _ = death_tx.send(name_for_child);
        });

        let conn = Self {
            writer,
            pending,
            next_id: AtomicI64::new(10), // 1-9 reserved for handshake
            server_name,
            request_timeout,
            _reader_handle,
            _child_handle,
            _stderr_handle,
        };

        // ── MCP Handshake ──────────────────────────────────
        // Uses `handshake_timeout` rather than the connection's steady-state
        // `request_timeout` — a slow cold start here shouldn't require
        // loosening the timeout applied to every later tool call.
        let init_result = conn
            .send_request_with_timeout(
                "initialize",
                serde_json::json!({
                    "protocolVersion": "2025-11-25",  // v0.4.0: Updated from 2025-03-26
                    "capabilities": {},
                    "clientInfo": {
                        "name": "mcplex",
                        "version": env!("CARGO_PKG_VERSION"),
                    }
                }),
                handshake_timeout,
            )
            .await
            .map_err(|e| {
                anyhow::anyhow!(
                    "MCP initialize handshake failed for '{}': {}",
                    conn.server_name,
                    e
                )
            })?;

        conn.send_notification("notifications/initialized").await?;

        let capabilities = init_result.get("capabilities").cloned().unwrap_or_default();

        info!(
            "🤝 MCP handshake complete for '{}' — capabilities: {}",
            conn.server_name,
            serde_json::to_string(&capabilities).unwrap_or_default()
        );

        Ok((conn, capabilities))
    }

    /// Send a JSON-RPC request and wait for the correlated response, using
    /// the connection's steady-state `request_timeout`.
    ///
    /// Returns the `result` field on success, or an error if the upstream
    /// returns a JSON-RPC error, the request times out, or the child dies.
    pub async fn send_request(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> anyhow::Result<serde_json::Value> {
        self.send_request_with_timeout(method, params, self.request_timeout)
            .await
    }

    /// Same as `send_request`, but with an explicit timeout override — used
    /// for the initial handshake, which may need a longer (or shorter)
    /// timeout than steady-state calls (see `handshake_timeout_secs`).
    /// A zero-duration timeout means "wait indefinitely".
    async fn send_request_with_timeout(
        &self,
        method: &str,
        params: serde_json::Value,
        timeout: Duration,
    ) -> anyhow::Result<serde_json::Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();

        // Register pending response
        {
            let mut map = self.pending.lock().map_err(|_| {
                anyhow::anyhow!("Pending map lock poisoned for '{}'", self.server_name)
            })?;
            map.insert(id, tx);
        }

        // Build JSON-RPC request
        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });

        let request_line = serde_json::to_string(&request)? + "\n";

        // Write to stdin
        {
            let mut writer = self.writer.lock().await;
            if let Err(e) = writer.write_all(request_line.as_bytes()).await {
                self.remove_pending(id);
                return Err(anyhow::anyhow!(
                    "Write to '{}' stdin failed: {}",
                    self.server_name,
                    e
                ));
            }
            if let Err(e) = writer.flush().await {
                self.remove_pending(id);
                return Err(anyhow::anyhow!(
                    "Flush to '{}' stdin failed: {}",
                    self.server_name,
                    e
                ));
            }
        }

        debug!("📤 [{}] → {} (id={})", self.server_name, method, id);

        // Wait for response — 0 duration means "no timeout, wait indefinitely"
        let recv_result = if timeout.is_zero() {
            rx.await.map_err(|_| {
                anyhow::anyhow!(
                    "Response channel for '{}' dropped (server may have died)",
                    self.server_name
                )
            })
        } else {
            tokio::time::timeout(timeout, rx)
                .await
                .map_err(|_| {
                    self.remove_pending(id);
                    anyhow::anyhow!(
                        "Request to '{}' timed out after {}s (method={}, id={})",
                        self.server_name,
                        timeout.as_secs(),
                        method,
                        id
                    )
                })?
                .map_err(|_| {
                    anyhow::anyhow!(
                        "Response channel for '{}' dropped (server may have died)",
                        self.server_name
                    )
                })
        };
        let result = recv_result?;

        match result {
            Ok(value) => {
                debug!("📥 [{}] ← {} (id={}) OK", self.server_name, method, id);
                Ok(value)
            }
            Err(error_msg) => {
                warn!(
                    "📥 [{}] ← {} (id={}) ERROR: {}",
                    self.server_name, method, id, error_msg
                );
                Err(anyhow::anyhow!(
                    "Upstream error from '{}': {}",
                    self.server_name,
                    error_msg
                ))
            }
        }
    }

    /// Send a JSON-RPC notification (no id, no response expected).
    pub async fn send_notification(&self, method: &str) -> anyhow::Result<()> {
        let notification = serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
        });

        let line = serde_json::to_string(&notification)? + "\n";

        let mut writer = self.writer.lock().await;
        writer.write_all(line.as_bytes()).await?;
        writer.flush().await?;

        debug!("📤 [{}] → {} (notification)", self.server_name, method);
        Ok(())
    }

    /// Remove a pending request entry (used on timeout / write failure).
    fn remove_pending(&self, id: i64) {
        if let Ok(mut map) = self.pending.lock() {
            map.remove(&id);
        }
    }
}

impl Drop for StdioConnection {
    fn drop(&mut self) {
        self._reader_handle.abort();
        // Aborting the child wait task drops the `Child` handle, which kills
        // the subprocess immediately because `kill_on_drop(true)` is set.
        self._child_handle.abort();
        if let Some(ref handle) = self._stderr_handle {
            handle.abort();
        }
    }
}

// ─────────────────────────────────────────────
// Background Reader Task
// ─────────────────────────────────────────────

/// Continuously reads JSON-RPC responses from a child's stdout and
/// resolves pending futures by matching the `id` field.
///
/// Also handles:
/// - Server-initiated notifications (logged, no id)
/// - Non-JSON lines from stdout (ignored)
/// - EOF (child stdout closed — all pending requests are failed)
async fn reader_loop(
    stdout: tokio::process::ChildStdout,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<PendingResult>>>>,
    server_name: String,
) {
    let reader = BufReader::new(stdout);
    let mut lines = reader.lines();

    loop {
        match lines.next_line().await {
            Ok(Some(line)) => {
                let trimmed = line.trim();
                if trimmed.is_empty() || !trimmed.starts_with('{') {
                    continue;
                }

                let parsed: serde_json::Value = match serde_json::from_str(trimmed) {
                    Ok(v) => v,
                    Err(_) => {
                        // Non-JSON output from the server (e.g. startup banners)
                        continue;
                    }
                };

                // Response (has id) or notification (no id)?
                if let Some(id) = parsed.get("id").and_then(|i| i.as_i64()) {
                    // It's a response — build the result and resolve the pending future
                    let result = if let Some(result_val) = parsed.get("result") {
                        Ok(result_val.clone())
                    } else if let Some(error_val) = parsed.get("error") {
                        let message = error_val
                            .get("message")
                            .and_then(|m| m.as_str())
                            .unwrap_or("Unknown error");
                        let code = error_val.get("code").and_then(|c| c.as_i64()).unwrap_or(-1);
                        Err(format!("{} (code: {})", message, code))
                    } else {
                        Err("Response has neither 'result' nor 'error'".to_string())
                    };

                    if let Ok(mut map) = pending.lock() {
                        if let Some(sender) = map.remove(&id) {
                            let _ = sender.send(result);
                        } else {
                            debug!(
                                "[{}] Response for unknown id={} (possibly timed out)",
                                server_name, id
                            );
                        }
                    }
                } else if let Some(method) = parsed.get("method").and_then(|m| m.as_str()) {
                    // Server-initiated notification
                    debug!("[{}] 📣 Server notification: {}", server_name, method);
                }
            }
            Ok(None) => {
                // EOF — child's stdout has closed
                info!("📡 [{}] stdout closed (server process ended)", server_name);
                break;
            }
            Err(e) => {
                error!("[{}] Error reading stdout: {}", server_name, e);
                break;
            }
        }
    }

    // Drain remaining pending requests with errors
    if let Ok(mut map) = pending.lock() {
        let count = map.len();
        for (id, sender) in map.drain() {
            let _ = sender.send(Err(format!(
                "Connection to '{}' lost while request id={} was pending",
                server_name, id
            )));
        }
        if count > 0 {
            warn!(
                "[{}] Drained {} pending request(s) after connection loss",
                server_name, count
            );
        }
    }
}

/// Extensions that Windows CreateProcessW / Rust std::process::Command
/// can spawn directly without invoking `cmd /C`.
#[cfg(any(windows, test))]
const WINDOWS_SPAWNABLE_EXTS: &[&str] = &[".com", ".exe", ".bat", ".cmd"];

/// Resolve a stdio command into an executable path.
/// On Windows, searches PATH + PATHEXT for .exe/.cmd/.bat/.com launchers so
/// bare commands like `npx`, `npm`, `node`, `uvx`, and `python` work safely
/// without shell invocation.
fn resolve_stdio_command(command: &str, extra_env: &HashMap<String, String>) -> std::path::PathBuf {
    #[cfg(windows)]
    {
        let path_env = extra_env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
            .map(|(_, v)| std::ffi::OsString::from(v))
            .or_else(|| std::env::var_os("PATH"));
        let pathext_env = extra_env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATHEXT"))
            .map(|(_, v)| std::ffi::OsString::from(v))
            .or_else(|| std::env::var_os("PATHEXT"));
        resolve_command_windows(command, path_env.as_deref(), pathext_env.as_deref())
    }
    #[cfg(not(windows))]
    {
        let _ = extra_env;
        std::path::PathBuf::from(command)
    }
}

#[cfg(any(windows, test))]
fn parse_windows_pathext(pathext_env: Option<&std::ffi::OsStr>) -> Vec<String> {
    let mut exts = Vec::new();
    if let Some(raw) = pathext_env {
        for part in raw.to_string_lossy().split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = if trimmed.starts_with('.') {
                trimmed.to_ascii_lowercase()
            } else {
                format!(".{}", trimmed.to_ascii_lowercase())
            };
            if WINDOWS_SPAWNABLE_EXTS.contains(&normalized.as_str()) && !exts.contains(&normalized)
            {
                exts.push(normalized);
            }
        }
    }
    if exts.is_empty() {
        return WINDOWS_SPAWNABLE_EXTS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
    }
    exts
}

#[cfg(any(windows, test))]
fn has_windows_spawnable_ext(command: &str) -> bool {
    std::path::Path::new(command)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            WINDOWS_SPAWNABLE_EXTS
                .iter()
                .any(|allowed| allowed.trim_start_matches('.').eq_ignore_ascii_case(e))
        })
}

#[cfg(any(windows, test))]
fn resolve_command_windows(
    command: &str,
    path_env: Option<&std::ffi::OsStr>,
    pathext_env: Option<&std::ffi::OsStr>,
) -> std::path::PathBuf {
    use std::path::PathBuf;

    let trimmed = command.trim();
    if trimmed.is_empty() {
        return PathBuf::from(command);
    }

    let exts = parse_windows_pathext(pathext_env);
    let has_exec_ext = has_windows_spawnable_ext(trimmed);
    let has_separator = trimmed.contains('\\') || trimmed.contains('/') || trimmed.contains(':');

    if has_separator {
        if has_exec_ext {
            return PathBuf::from(trimmed);
        }
        for ext in &exts {
            let candidate = PathBuf::from(format!("{}{}", trimmed, ext));
            if candidate.is_file() {
                return candidate;
            }
        }
        return PathBuf::from(trimmed);
    }

    if let Some(path_val) = path_env {
        for dir in std::env::split_paths(path_val) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            if has_exec_ext {
                let candidate = dir.join(trimmed);
                if candidate.is_file() {
                    return candidate;
                }
            } else {
                for ext in &exts {
                    let candidate = dir.join(format!("{}{}", trimmed, ext));
                    if candidate.is_file() {
                        return candidate;
                    }
                }
            }
        }
    }

    PathBuf::from(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::path::PathBuf;

    #[test]
    fn test_windows_command_resolution_via_path_and_pathext() {
        let base = std::env::temp_dir().join(format!(
            "mcplex_stdio_resolve_test_{}",
            uuid::Uuid::new_v4()
        ));
        let dir1 = base.join("bin1");
        let dir2 = base.join("bin2");
        std::fs::create_dir_all(&dir1).expect("create dir1");
        std::fs::create_dir_all(&dir2).expect("create dir2");

        // Simulate Node.js on Windows: extensionless POSIX shim + .ps1 + .cmd
        std::fs::write(dir1.join("npx"), "#!/bin/sh\n").unwrap();
        std::fs::write(dir1.join("npx.ps1"), "# ps1\n").unwrap();
        std::fs::write(dir1.join("npx.cmd"), "@echo off\n").unwrap();
        std::fs::write(dir1.join("node.exe"), "mz").unwrap();
        std::fs::write(dir2.join("uvx.exe"), "mz").unwrap();
        std::fs::write(dir2.join("python3.11.exe"), "mz").unwrap();
        std::fs::write(dir2.join("dual.exe"), "mz").unwrap();
        std::fs::write(dir2.join("dual.cmd"), "@echo off\n").unwrap();

        let path_env = std::env::join_paths([&dir1, &dir2]).expect("join paths");
        let pathext = OsStr::new(".COM;.EXE;.BAT;.CMD;.PS1;.JS");

        assert_eq!(
            resolve_command_windows("npx", Some(&path_env), Some(pathext)),
            dir1.join("npx.cmd")
        );
        assert_eq!(
            resolve_command_windows("node", Some(&path_env), Some(pathext)),
            dir1.join("node.exe")
        );
        assert_eq!(
            resolve_command_windows("uvx", Some(&path_env), Some(pathext)),
            dir2.join("uvx.exe")
        );
        assert_eq!(
            resolve_command_windows("python3.11", Some(&path_env), Some(pathext)),
            dir2.join("python3.11.exe")
        );
        // Explicit extension is not double-suffixed
        assert_eq!(
            resolve_command_windows("npx.cmd", Some(&path_env), Some(pathext)),
            dir1.join("npx.cmd")
        );
        // PATHEXT precedence order is respected
        assert_eq!(
            resolve_command_windows("dual", Some(&path_env), Some(pathext)),
            dir2.join("dual.exe")
        );
        assert_eq!(
            resolve_command_windows("dual", Some(&path_env), Some(OsStr::new(".CMD;.EXE"))),
            dir2.join("dual.cmd")
        );
        // Explicit path without extension resolves to .cmd instead of POSIX shim
        let explicit_npx = dir1.join("npx");
        assert_eq!(
            resolve_command_windows(
                &explicit_npx.to_string_lossy(),
                Some(&path_env),
                Some(pathext)
            ),
            dir1.join("npx.cmd")
        );
        // Unknown command falls back cleanly
        assert_eq!(
            resolve_command_windows("nonexistent_mcplex_cmd", Some(&path_env), Some(pathext)),
            PathBuf::from("nonexistent_mcplex_cmd")
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
