// MCPlex — Transport Layer
// Handles stdio and Streamable HTTP transports for both client-facing and upstream connections

use axum::{
    extract::DefaultBodyLimit,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use std::collections::HashMap;
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use tracing::{debug, error, info, warn};

use crate::config::RouterMode;
use crate::observe::metrics::EventType;
use crate::protocol::*;
use crate::AppState;

/// Start the main MCP gateway HTTP server
pub async fn start_gateway_server(addr: &str, state: Arc<AppState>) -> anyhow::Result<()> {
    let config = state.config.read().await;
    let has_api_key = config.gateway.api_key.is_some();
    let rate_limit = config.gateway.rate_limit_rps;
    let api_key_count = config.api_keys.values().filter(|c| c.enabled).count();
    let cors_origins = config.gateway.cors_origins.clone();
    let listen_addr = config.gateway.listen.clone();
    drop(config);

    if has_api_key {
        info!("🔑 API key authentication enabled");
    }
    if rate_limit > 0 {
        info!("🚦 Rate limiting: {} req/s", rate_limit);
    }
    if api_key_count > 0 {
        info!(
            "🔐 Multi-tenant role binding enabled for {} API key(s)",
            api_key_count
        );
    }

    let app = Router::new()
        .route("/", get(health_check))
        .route("/health", get(health_check))
        .route("/mcp", post(handle_mcp_request))
        .route("/sse", get(handle_sse))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            auth_and_rate_limit_middleware,
        ))
        .layer(axum::middleware::from_fn(
            gateway_security_headers_middleware,
        ))
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(build_cors_layer(
            cors_origins,
            Some(listen_addr),
            Arc::clone(&state),
        ))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("🌐 Gateway server started on {}", addr);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;

    Ok(())
}

/// Health check endpoint
async fn health_check(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let multiplexer = state.multiplexer.read().await;
    let config = state.config.read().await;

    let counters = state.metrics.get_counters();
    let uptime_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .saturating_sub(counters.started_at_epoch);

    let hours = uptime_secs / 3600;
    let minutes = (uptime_secs % 3600) / 60;
    let seconds = uptime_secs % 60;
    let uptime = if hours > 0 {
        format!("{}h {}m {}s", hours, minutes, seconds)
    } else if minutes > 0 {
        format!("{}m {}s", minutes, seconds)
    } else {
        format!("{}s", seconds)
    };

    Json(serde_json::json!({
        "status": "ok",
        "service": "mcplex",
        "version": env!("CARGO_PKG_VERSION"),
        "uptime": uptime,
        "servers": multiplexer.get_server_statuses(),
        "router": {
            "mode": format!("{:?}", config.router.mode),
            "strategy": format!("{:?}", config.router.strategy),
            "top_k": config.router.top_k,
        },
        "cache": {
            "enabled": config.cache.enabled,
            "ttl": config.cache.ttl_seconds,
        }
    }))
}

/// Handle incoming MCP JSON-RPC requests over HTTP
async fn handle_mcp_request(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(request): Json<JsonRpcRequest>,
) -> axum::response::Response {
    let start = std::time::Instant::now();
    let method = request.method.clone();
    let request_id = request.id.clone();

    debug!("📥 MCP request: method={}", method);

    // Per JSON-RPC 2.0 and MCP Streamable HTTP spec, notifications (requests
    // without an `id`) must be acknowledged with HTTP 202 Accepted and an empty body.
    if request_id.is_none() {
        debug!("Received JSON-RPC notification: {}", method);
        return StatusCode::ACCEPTED.into_response();
    }

    let trusted_role = headers
        .get("x-mcplex-role")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let response = match method.as_str() {
        "initialize" => handle_initialize(&state, &request).await,
        // Legacy clients may occasionally attach an `id` to initialized lifecycle messages
        "initialized" | "notifications/initialized" => {
            debug!("Received lifecycle message with id: {}", method);
            JsonRpcResponse::success(request_id.clone(), serde_json::json!({}))
        }
        "tools/list" => handle_tools_list(&state, &request, trusted_role.as_deref()).await,
        "tools/call" => handle_tools_call(&state, &request, &headers).await,
        "resources/list" => handle_resources_list(&state, &request, trusted_role.as_deref()).await,
        "resources/read" => handle_resources_read(&state, &request, trusted_role.as_deref()).await,
        "prompts/list" => handle_prompts_list(&state, &request, trusted_role.as_deref()).await,
        "prompts/get" => handle_prompts_get(&state, &request, trusted_role.as_deref()).await,
        "ping" => JsonRpcResponse::success(request_id.clone(), serde_json::json!({})),
        // Known but unimplemented 2025-06-18 spec methods — return proper
        // JSON-RPC -32601 without noisy WARN logs. Clients like Claude Code
        // send these speculatively and handle the error gracefully.
        "resources/templates/list" => {
            debug!("📋 Unimplemented spec method (2025-06-18): {}", method);
            JsonRpcResponse::error(
                request_id.clone(),
                error_codes::METHOD_NOT_FOUND,
                &format!("Method '{}' is not supported by this server", method),
            )
        }
        _ => {
            warn!("Unknown method: {}", method);
            JsonRpcResponse::error(
                request_id.clone(),
                error_codes::METHOD_NOT_FOUND,
                &format!("Method '{}' not found", method),
            )
        }
    };

    let elapsed = start.elapsed();
    state.metrics.record_event(EventType::Request {
        method: method.clone(),
        duration_ms: elapsed.as_millis() as u64,
        success: response.error.is_none(),
    });

    debug!(
        "📤 MCP response: method={} elapsed={}ms",
        method,
        elapsed.as_millis()
    );

    (StatusCode::OK, Json(response)).into_response()
}

/// Handle SSE connections (Streamable HTTP transport)
///
/// Implements the MCP Streamable HTTP transport SSE endpoint.
/// Clients connect here to receive the MCP endpoint URL, then send
/// JSON-RPC requests to that endpoint. The server pushes events
/// for notifications like tools/list_changed.
async fn handle_sse(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    use axum::response::sse::{Event, KeepAlive, Sse};

    // Create a stream that:
    // 1. Sends the endpoint event immediately
    // 2. Sends periodic keepalive pings
    // 3. Could send notifications (tools/list_changed, etc.)

    let config = state.config.read().await;
    let listen = config.gateway.listen.clone();
    drop(config);

    // If bound to 0.0.0.0, emit 127.0.0.1 so clients get a routable URL
    let client_addr = if listen.starts_with("0.0.0.0") {
        listen.replacen("0.0.0.0", "127.0.0.1", 1)
    } else {
        listen
    };
    let endpoint_url = format!("http://{}/mcp", client_addr);

    let initial_event = Event::default().event("endpoint").data(endpoint_url);

    let stream = async_stream::stream! {
        // Send the endpoint URL first
        yield Ok::<_, std::convert::Infallible>(initial_event);

        // Then send periodic server status events
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));

        loop {
            interval.tick().await;

            let multiplexer = state.multiplexer.read().await;
            let statuses = multiplexer.get_server_statuses();
            let tool_count = multiplexer.get_all_tools().len();
            drop(multiplexer);

            let status_data = serde_json::json!({
                "type": "server_status",
                "servers": statuses,
                "total_tools": tool_count,
            });

            let event = Event::default()
                .event("status")
                .data(serde_json::to_string(&status_data).unwrap_or_default());

            yield Ok(event);
        }
    };

    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// Handle initialize request
async fn handle_initialize(state: &AppState, request: &JsonRpcRequest) -> JsonRpcResponse {
    let config = state.config.read().await;

    // Generate instructions for meta-tool mode to bootstrap the pattern
    let instructions = if config.router.mode == RouterMode::MetaTool {
        Some(
            "This MCP server is a gateway (MCPlex) that provides access to tools from multiple backend servers. \
             Instead of listing all tools directly, it exposes discovery tools: \
             1. Call mcplex_find_tools with a natural language description of what you need. \
             2. Review the returned tools and their schemas. \
             3. Call mcplex_call_tool with the exact tool name and arguments. \
             You can also call mcplex_list_categories to see all available tool groups."
                .to_string(),
        )
    } else {
        None
    };

    let result = InitializeResult {
        protocol_version: "2025-11-25".to_string(), // v0.4.0: Updated from 2025-03-26
        capabilities: ServerCapabilities {
            tools: Some(ToolsCapability { list_changed: true }),
            resources: Some(serde_json::json!({})),
            prompts: Some(serde_json::json!({})),
        },
        server_info: ServerInfo {
            name: config.gateway.name.clone(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
        instructions,
    };

    JsonRpcResponse::success(
        request.id.clone(),
        serde_json::to_value(result).unwrap_or_default(),
    )
}

// ─────────────────────────────────────────────
// Meta-Tool Definitions
// ─────────────────────────────────────────────

/// Build the 3 MCPlex meta-tool definitions (~200 tokens total)
fn build_meta_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "mcplex_find_tools".to_string(),
            description: Some(
                "Search for available tools by describing what you want to do. \
                 Returns the most relevant tools with their full schemas. \
                 Always call this before using mcplex_call_tool."
                    .to_string(),
            ),
            input_schema: Some(serde_json::json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Natural language description of what you want to accomplish"
                    }
                },
                "required": ["query"]
            })),
        },
        ToolDefinition {
            name: "mcplex_call_tool".to_string(),
            description: Some(
                "Execute a tool discovered via mcplex_find_tools. \
                 Pass the exact tool name and arguments as specified in the tool's schema."
                    .to_string(),
            ),
            input_schema: Some(serde_json::json!({
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "The exact name of the tool to call (from mcplex_find_tools results)"
                    },
                    "arguments": {
                        "type": "object",
                        "description": "Arguments to pass to the tool, matching its inputSchema"
                    }
                },
                "required": ["name"]
            })),
        },
        ToolDefinition {
            name: "mcplex_list_categories".to_string(),
            description: Some(
                "List all available tool categories (server groups) with tool counts. \
                 Use this to explore what's available before searching."
                    .to_string(),
            ),
            input_schema: Some(serde_json::json!({
                "type": "object",
                "properties": {}
            })),
        },
    ]
}

/// Handle tools/list — the core of MCPlex magic
/// Behavior depends on router.mode:
/// - MetaTool: returns 3 gateway meta-tools (~200 tokens)
/// - Passthrough: returns all real tools directly
/// - Legacy: uses _mcplex_query param for filtering
async fn handle_tools_list(
    state: &AppState,
    request: &JsonRpcRequest,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let config = state.config.read().await;
    let mode = config.router.mode.clone();
    drop(config);

    match mode {
        RouterMode::MetaTool => handle_tools_list_metatool(state, request).await,
        RouterMode::Passthrough => {
            handle_tools_list_passthrough(state, request, trusted_role).await
        }
        RouterMode::Legacy => handle_tools_list_legacy(state, request, trusted_role).await,
    }
}

/// MetaTool mode: return only the 3 meta-tools
async fn handle_tools_list_metatool(state: &AppState, request: &JsonRpcRequest) -> JsonRpcResponse {
    let multiplexer = state.multiplexer.read().await;
    let all_tools = multiplexer.get_all_tools();

    let meta_tools = build_meta_tools();

    info!(
        "🧠 Meta-tool mode: returning {} meta-tools (hiding {} real tools)",
        meta_tools.len(),
        all_tools.len()
    );

    state.metrics.record_event(EventType::ToolsList {
        total: all_tools.len(),
        visible: meta_tools.len(),
    });

    let result = ToolsListResult {
        tools: meta_tools,
        next_cursor: None,
    };

    JsonRpcResponse::success(
        request.id.clone(),
        serde_json::to_value(result).unwrap_or_default(),
    )
}

/// Passthrough mode: return all real tools (no routing)
async fn handle_tools_list_passthrough(
    state: &AppState,
    request: &JsonRpcRequest,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let multiplexer = state.multiplexer.read().await;
    let all_tools = multiplexer.get_all_tools();

    // Apply security filtering
    let security = state.security.read().await;
    let visible_tools: Vec<&RegisteredTool> = all_tools
        .iter()
        .filter(|tool| security.is_tool_allowed(&tool.fqn, trusted_role))
        .collect();

    let colliding = colliding_bare_tool_names(&all_tools);
    let tool_defs: Vec<ToolDefinition> = visible_tools
        .iter()
        .map(|t| {
            let mut def = t.definition.clone();
            if colliding.contains(def.name.as_str())
                || multiplexer.find_tool_server(&def.name).is_none()
            {
                def.name = t.fqn.clone();
            }
            def
        })
        .collect();

    state.metrics.record_event(EventType::ToolsList {
        total: all_tools.len(),
        visible: visible_tools.len(),
    });

    let result = ToolsListResult {
        tools: tool_defs,
        next_cursor: None,
    };

    JsonRpcResponse::success(
        request.id.clone(),
        serde_json::to_value(result).unwrap_or_default(),
    )
}

/// Legacy mode: use _mcplex_query param for filtering (deprecated)
async fn handle_tools_list_legacy(
    state: &AppState,
    request: &JsonRpcRequest,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let multiplexer = state.multiplexer.read().await;
    let router = state.router.read().await;
    let config = state.config.read().await;

    let all_tools = multiplexer.get_all_tools();

    // Check if there's a cursor/query hint for filtering
    let query_hint = request
        .params
        .as_ref()
        .and_then(|p| p.get("_mcplex_query"))
        .and_then(|q| q.as_str())
        .map(|s| s.to_string());

    // Apply routing if a query hint is provided
    let filtered_tools = if let Some(ref query) = query_hint {
        let routed = router.route(query, &all_tools, config.router.top_k);
        info!(
            "🧠 Routed {} → {} tools (from {} total)",
            query,
            routed.len(),
            all_tools.len()
        );

        state.metrics.record_event(EventType::Routing {
            query: query.clone(),
            total_tools: all_tools.len(),
            selected_tools: routed.len(),
        });

        routed
    } else {
        all_tools.clone()
    };

    // Apply security filtering
    let security = state.security.read().await;
    let visible_tools: Vec<&RegisteredTool> = filtered_tools
        .iter()
        .filter(|tool| security.is_tool_allowed(&tool.fqn, trusted_role))
        .collect();

    let colliding = colliding_bare_tool_names(&all_tools);
    let tool_defs: Vec<ToolDefinition> = visible_tools
        .iter()
        .map(|t| {
            let mut def = t.definition.clone();
            if colliding.contains(def.name.as_str())
                || multiplexer.find_tool_server(&def.name).is_none()
            {
                def.name = t.fqn.clone();
            }
            def
        })
        .collect();

    let result = ToolsListResult {
        tools: tool_defs,
        next_cursor: None,
    };

    state.metrics.record_event(EventType::ToolsList {
        total: all_tools.len(),
        visible: visible_tools.len(),
    });

    JsonRpcResponse::success(
        request.id.clone(),
        serde_json::to_value(result).unwrap_or_default(),
    )
}

/// Handle tools/call — execute a tool on the appropriate upstream server
/// Also intercepts meta-tool calls (mcplex_find_tools, mcplex_call_tool, mcplex_list_categories)
async fn handle_tools_call(
    state: &AppState,
    request: &JsonRpcRequest,
    headers: &HeaderMap,
) -> JsonRpcResponse {
    let start = std::time::Instant::now();

    // Parse tool call params
    let params: ToolCallParams = match request
        .params
        .as_ref()
        .and_then(|p| serde_json::from_value(p.clone()).ok())
    {
        Some(p) => p,
        None => {
            return JsonRpcResponse::error(
                request.id.clone(),
                error_codes::INVALID_PARAMS,
                "Missing or invalid tool call parameters",
            );
        }
    };

    let tool_name = params.name.clone();

    if let Err(reason) = validate_tool_call_params(&params) {
        warn!("🚫 Rejected invalid tool call '{}': {}", tool_name, reason);
        state.metrics.record_event(EventType::Security {
            kind: "invalid_tool_call".to_string(),
            target: Some(tool_name.clone()),
            detail: Some(reason.to_string()),
        });
        return JsonRpcResponse::error(
            request.id.clone(),
            error_codes::INVALID_PARAMS,
            &format!("Invalid tool call parameters: {}", reason),
        );
    }

    let trusted_role = headers
        .get("x-mcplex-role")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    // ── Meta-tool interception ─────────────────────────
    // These are handled by the gateway itself, not forwarded upstream
    match tool_name.as_str() {
        "mcplex_find_tools" => {
            return handle_meta_find_tools(state, request, &params, trusted_role.as_deref()).await;
        }
        "mcplex_call_tool" => {
            return handle_meta_call_tool(state, request, &params, trusted_role.clone()).await;
        }
        "mcplex_list_categories" => {
            return handle_meta_list_categories(state, request, trusted_role.as_deref()).await;
        }
        _ => {} // Fall through to normal tool dispatch
    }

    // ── Normal tool dispatch ───────────────────────────
    dispatch_real_tool(state, request, &params, start, trusted_role).await
}

/// Meta-tool: mcplex_find_tools — search for tools by intent
///
/// Fixes #10: Now emits EventType::ToolCall so the dashboard’s Tool Statistics
/// section populates correctly even when clients only use meta-tool discovery.
async fn handle_meta_find_tools(
    state: &AppState,
    request: &JsonRpcRequest,
    params: &ToolCallParams,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let meta_start = std::time::Instant::now();

    let query = params
        .arguments
        .as_ref()
        .and_then(|a| a.get("query"))
        .and_then(|q| q.as_str())
        .unwrap_or("")
        .to_string();

    if query.is_empty() {
        // Record the failed call so the dashboard reflects actual gateway activity
        state.metrics.record_event(EventType::ToolCall {
            tool_name: "mcplex_find_tools".to_string(),
            server_name: "mcplex".to_string(),
            duration_ms: meta_start.elapsed().as_millis() as u64,
            success: false,
        });
        return JsonRpcResponse::error(
            request.id.clone(),
            error_codes::INVALID_PARAMS,
            "Missing required parameter 'query' for mcplex_find_tools",
        );
    }

    let multiplexer = state.multiplexer.read().await;
    let router = state.router.read().await;
    let config = state.config.read().await;
    let security = state.security.read().await;

    let all_tools = multiplexer.get_all_tools();

    // Apply routing
    let routed = router.route(&query, &all_tools, config.router.top_k);

    info!(
        "🧠 mcplex_find_tools: '{}' → {} tools (from {} total)",
        query,
        routed.len(),
        all_tools.len()
    );

    state.metrics.record_event(EventType::Routing {
        query: query.clone(),
        total_tools: all_tools.len(),
        selected_tools: routed.len(),
    });

    if let Some(ref bridge) = state.agentlens {
        bridge.forward_routing_event(&query, all_tools.len(), routed.len());
    }

    let colliding = colliding_bare_tool_names(&all_tools);

    // Apply security filtering and build response with full schemas.
    // Colliding bare tool names emit canonical `server/tool` FQN in `name`,
    // and every entry includes `fqn` for unambiguous invocation.
    let tool_results: Vec<serde_json::Value> = routed
        .iter()
        .filter(|tool| security.is_tool_allowed(&tool.fqn, trusted_role))
        .map(|tool| {
            let is_ambiguous = colliding.contains(tool.definition.name.as_str())
                || multiplexer
                    .find_tool_server(&tool.definition.name)
                    .is_none();
            format_discovered_tool(tool, is_ambiguous)
        })
        .collect();

    let result = serde_json::json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(&serde_json::json!({
                "query": query,
                "matched_tools": tool_results.len(),
                "total_tools": all_tools.len(),
                "tools": tool_results,
            })).unwrap_or_default()
        }]
    });

    // Record ToolCall for this meta-tool invocation (fixes #10)
    state.metrics.record_event(EventType::ToolCall {
        tool_name: "mcplex_find_tools".to_string(),
        server_name: "mcplex".to_string(),
        duration_ms: meta_start.elapsed().as_millis() as u64,
        success: true,
    });

    JsonRpcResponse::success(request.id.clone(), result)
}

/// Meta-tool: mcplex_call_tool — proxy a call to a real upstream tool
/// Routes through the full security/audit/cache pipeline
async fn handle_meta_call_tool(
    state: &AppState,
    request: &JsonRpcRequest,
    params: &ToolCallParams,
    trusted_role: Option<String>,
) -> JsonRpcResponse {
    let start = std::time::Instant::now();

    let real_tool_name = params
        .arguments
        .as_ref()
        .and_then(|a| a.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("")
        .to_string();

    if real_tool_name.is_empty() {
        return JsonRpcResponse::error(
            request.id.clone(),
            error_codes::INVALID_PARAMS,
            "Missing required parameter 'name' for mcplex_call_tool",
        );
    }

    let real_arguments = params
        .arguments
        .as_ref()
        .and_then(|a| a.get("arguments"))
        .cloned();

    // Build a real ToolCallParams for the upstream call and validate it
    // (the outer check only validated `mcplex_call_tool` itself, not inner args)
    let real_params = ToolCallParams {
        name: real_tool_name.clone(),
        arguments: real_arguments,
    };

    if let Err(reason) = validate_tool_call_params(&real_params) {
        warn!(
            "🚫 Rejected invalid inner tool call '{}' via mcplex_call_tool: {}",
            real_tool_name, reason
        );
        state.metrics.record_event(EventType::Security {
            kind: "invalid_tool_call".to_string(),
            target: Some(real_tool_name.clone()),
            detail: Some(reason.to_string()),
        });
        return JsonRpcResponse::error(
            request.id.clone(),
            error_codes::INVALID_PARAMS,
            &format!("Invalid tool call parameters: {}", reason),
        );
    }

    info!("🔧 mcplex_call_tool: dispatching '{}'", real_tool_name);

    // Dispatch through the normal tool call pipeline (security, cache, audit)
    dispatch_real_tool(state, request, &real_params, start, trusted_role).await
}

/// Meta-tool: mcplex_list_categories — list server groups with tool counts
///
/// Fixes #10: Now emits EventType::ToolCall so the dashboard populates
/// even when clients only call discovery meta-tools.
async fn handle_meta_list_categories(
    state: &AppState,
    request: &JsonRpcRequest,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let meta_start = std::time::Instant::now();

    let multiplexer = state.multiplexer.read().await;
    let security = state.security.read().await;
    let all_tools = multiplexer.get_all_tools();

    // Group tools by server name (filtered by caller's role)
    let mut categories: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut visible_count = 0usize;
    for tool in &all_tools {
        if !security.is_tool_allowed(&tool.fqn, trusted_role) {
            continue;
        }
        visible_count += 1;
        categories
            .entry(tool.server_name.clone())
            .or_default()
            .push(tool.definition.name.clone());
    }

    let category_list: Vec<serde_json::Value> = categories
        .iter()
        .map(|(server, tools)| {
            serde_json::json!({
                "category": server,
                "tool_count": tools.len(),
                "tools": tools,
            })
        })
        .collect();

    let result = serde_json::json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(&serde_json::json!({
                "total_categories": category_list.len(),
                "total_tools": visible_count,
                "categories": category_list,
            })).unwrap_or_default()
        }]
    });

    // Record ToolCall for this meta-tool invocation (fixes #10)
    state.metrics.record_event(EventType::ToolCall {
        tool_name: "mcplex_list_categories".to_string(),
        server_name: "mcplex".to_string(),
        duration_ms: meta_start.elapsed().as_millis() as u64,
        success: true,
    });

    JsonRpcResponse::success(request.id.clone(), result)
}

/// Dispatch a real tool call through the full security/audit/cache pipeline
async fn dispatch_real_tool(
    state: &AppState,
    request: &JsonRpcRequest,
    params: &ToolCallParams,
    start: std::time::Instant,
    trusted_role: Option<String>,
) -> JsonRpcResponse {
    let tool_name = params.name.clone();

    // Role must come from the server-verified `trusted_role` (set by the auth
    // middleware only after a successful API key match — see
    // `auth_and_rate_limit_middleware`). Never honor a client-supplied
    // `_mcplex_role` in the request params: when no api_key/api_keys are
    // configured, trusted_role is always None, and falling back to a
    // client-controlled value here would let any caller self-assert
    // "admin" and bypass RBAC entirely.
    let role = trusted_role;

    // Resolve owning server and bare tool name first so security checks
    // always evaluate the canonical `server/tool` FQN and upstream calls
    // always receive the bare tool name.
    let (resolved_server, bare_name, fqn) = if let Some((srv, bare)) = tool_name.split_once('/') {
        let mux = state.multiplexer.read().await;
        let owner = mux
            .find_tool_server(&tool_name)
            .or_else(|| Some(srv.to_string()));
        drop(mux);
        (owner, bare.to_string(), format!("{}/{}", srv, bare))
    } else {
        let mux = state.multiplexer.read().await;
        let owner = mux.find_tool_server(&tool_name);
        drop(mux);
        let canonical_fqn = match owner {
            Some(ref srv) => format!("{}/{}", srv, tool_name),
            None => tool_name.clone(),
        };
        (owner, tool_name.clone(), canonical_fqn)
    };

    // Security check (with canonical FQN and role if available)
    let security = state.security.read().await;
    if !security.is_tool_allowed(&fqn, role.as_deref()) {
        warn!(
            "🚫 Tool call blocked by security policy: {} (role: {:?})",
            fqn, role
        );
        state.metrics.record_event(EventType::Security {
            kind: "blocked_tool".to_string(),
            target: Some(fqn.clone()),
            detail: Some(format!("role={}", role.as_deref().unwrap_or("none"))),
        });
        security.audit_blocked_call(&fqn, "security_policy");
        if let Some(ref bridge) = state.agentlens {
            bridge.forward_security_event("blocked_tool", &fqn, "security_policy");
        }
        return JsonRpcResponse::error(
            request.id.clone(),
            -32001,
            &format!("Tool '{}' is not allowed by security policy", tool_name),
        );
    }

    // Check cache first (if enabled)
    let config = state.config.read().await;
    let cache_enabled = config.cache.enabled;
    drop(config);

    if cache_enabled {
        if let Some(cached_result) = state.cache.get(&fqn, role.as_deref(), &params.arguments) {
            let elapsed = start.elapsed();
            state.metrics.record_event(EventType::ToolCall {
                tool_name: bare_name.clone(),
                server_name: "cache".to_string(),
                duration_ms: elapsed.as_millis() as u64,
                success: true,
            });
            return JsonRpcResponse::success(request.id.clone(), cached_result);
        }
    }

    // Dispatch to owning server
    let multiplexer = state.multiplexer.read().await;
    let server_name = resolved_server.and_then(|srv| {
        // Verify the tool is actually registered in the multiplexer index
        multiplexer
            .find_tool_server(&fqn)
            .or_else(|| multiplexer.find_tool_server(&bare_name))
            .or(Some(srv))
            .filter(|_| {
                multiplexer.find_tool_server(&fqn).is_some()
                    || multiplexer.find_tool_server(&bare_name).is_some()
            })
    });

    match server_name {
        Some(server) => {
            debug!("🔧 Dispatching tool '{}' to server '{}'", bare_name, server);

            let upstream_params = ToolCallParams {
                name: bare_name.clone(),
                arguments: params.arguments.clone(),
            };

            // Execute the tool call on the upstream server with the bare tool name
            let result = multiplexer.call_tool(&server, &upstream_params).await;
            let elapsed = start.elapsed();
            let duration_ms = elapsed.as_millis() as u64;

            // Record metrics
            state.metrics.record_event(EventType::ToolCall {
                tool_name: bare_name.clone(),
                server_name: server.clone(),
                duration_ms,
                success: result.is_ok(),
            });

            // Forward to AgentLens if enabled
            if let Some(ref bridge) = state.agentlens {
                bridge.forward_tool_call(&fqn, &server, duration_ms, result.is_ok());
            }

            // Audit log
            security.audit_tool_call(&fqn, &server, &upstream_params, duration_ms);

            match result {
                Ok(result_value) => {
                    // Store in cache if enabled (keyed by canonical server/tool FQN)
                    if cache_enabled {
                        state.cache.put(
                            &fqn,
                            role.as_deref(),
                            &params.arguments,
                            result_value.clone(),
                        );
                    }
                    JsonRpcResponse::success(request.id.clone(), result_value)
                }
                Err(e) => {
                    error!("Tool call failed: {} — {}", tool_name, e);
                    JsonRpcResponse::error(
                        request.id.clone(),
                        error_codes::INTERNAL_ERROR,
                        &format!("Tool execution failed: {}", e),
                    )
                }
            }
        }
        None => {
            warn!("Tool not found: {}", tool_name);
            JsonRpcResponse::error(
                request.id.clone(),
                error_codes::INVALID_PARAMS,
                &format!("Tool '{}' not found in any connected server", tool_name),
            )
        }
    }
}

/// Handle resources/list — aggregate resources from all upstream servers
async fn handle_resources_list(
    state: &AppState,
    request: &JsonRpcRequest,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let multiplexer = state.multiplexer.read().await;
    let all_resources = multiplexer.get_all_resources();
    let security = state.security.read().await;

    let resource_defs: Vec<ResourceDefinition> = all_resources
        .iter()
        .filter(|r| security.is_resource_allowed_for_role(&r.server_name, &r.fqn, trusted_role))
        .map(|r| r.definition.clone())
        .collect();

    let result = ResourcesListResult {
        resources: resource_defs,
        next_cursor: None,
    };

    JsonRpcResponse::success(
        request.id.clone(),
        serde_json::to_value(result).unwrap_or_default(),
    )
}

/// Handle resources/read — forward to the appropriate upstream server
async fn handle_resources_read(
    state: &AppState,
    request: &JsonRpcRequest,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let start = std::time::Instant::now();
    let uri = match request
        .params
        .as_ref()
        .and_then(|p| p.get("uri"))
        .and_then(|u| u.as_str())
    {
        Some(u) => u.to_string(),
        None => {
            return JsonRpcResponse::error(
                request.id.clone(),
                error_codes::INVALID_PARAMS,
                "Missing 'uri' parameter in resources/read request",
            );
        }
    };

    // Basic input hygiene: cap URI length to prevent abuse
    if uri.len() > 2048 {
        state.metrics.record_event(EventType::Security {
            kind: "invalid_resource_uri".to_string(),
            target: None,
            detail: Some("uri exceeds 2048 characters".to_string()),
        });
        return JsonRpcResponse::error(
            request.id.clone(),
            error_codes::INVALID_PARAMS,
            "Resource URI exceeds maximum length of 2048 characters",
        );
    }

    let multiplexer = state.multiplexer.read().await;
    let security = state.security.read().await;
    if let Some(srv) = multiplexer.find_resource_server(&uri) {
        let fqn = format!("{}/{}", srv, uri);
        if !security.is_resource_allowed_for_role(&srv, &fqn, trusted_role) {
            warn!(
                "🚫 Resource read blocked by security policy: {} (role: {:?})",
                fqn, trusted_role
            );
            state.metrics.record_event(EventType::Security {
                kind: "blocked_resource".to_string(),
                target: Some(fqn.clone()),
                detail: Some(format!("role={}", trusted_role.unwrap_or("none"))),
            });
            security.audit_blocked_call(&fqn, "security_policy");
            return JsonRpcResponse::error(
                request.id.clone(),
                -32001,
                &format!("Resource '{}' is not allowed by security policy", uri),
            );
        }
    } else if trusted_role.is_none() && state.config.read().await.security.enable_rbac {
        return JsonRpcResponse::error(
            request.id.clone(),
            -32001,
            &format!("Resource '{}' is not allowed by security policy", uri),
        );
    }

    match multiplexer.read_resource(&uri).await {
        Ok(result) => {
            security.audit_access("resource_read", &uri, start.elapsed().as_millis() as u64);
            JsonRpcResponse::success(request.id.clone(), result)
        }
        Err(e) => {
            warn!("Resource read failed for '{}': {}", uri, e);
            JsonRpcResponse::error(
                request.id.clone(),
                error_codes::INVALID_PARAMS,
                &format!("Resource '{}' not found or read failed: {}", uri, e),
            )
        }
    }
}

/// Handle prompts/list — aggregate prompts from all upstream servers
async fn handle_prompts_list(
    state: &AppState,
    request: &JsonRpcRequest,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let multiplexer = state.multiplexer.read().await;
    let all_prompts = multiplexer.get_all_prompts();
    let security = state.security.read().await;

    let prompt_defs: Vec<PromptDefinition> = all_prompts
        .iter()
        .filter(|p| security.is_prompt_allowed_for_role(&p.server_name, &p.fqn, trusted_role))
        .map(|p| p.definition.clone())
        .collect();

    let result = PromptsListResult {
        prompts: prompt_defs,
        next_cursor: None,
    };

    JsonRpcResponse::success(
        request.id.clone(),
        serde_json::to_value(result).unwrap_or_default(),
    )
}

/// Handle prompts/get — forward to the appropriate upstream server
async fn handle_prompts_get(
    state: &AppState,
    request: &JsonRpcRequest,
    trusted_role: Option<&str>,
) -> JsonRpcResponse {
    let start = std::time::Instant::now();
    let (name, arguments) = match request.params.as_ref() {
        Some(params) => {
            let name = params
                .get("name")
                .and_then(|n| n.as_str())
                .map(|s| s.to_string());
            let arguments = params.get("arguments").cloned();
            (name, arguments)
        }
        None => (None, None),
    };

    let name = match name {
        Some(n) => n,
        None => {
            return JsonRpcResponse::error(
                request.id.clone(),
                error_codes::INVALID_PARAMS,
                "Missing 'name' parameter in prompts/get request",
            );
        }
    };

    let multiplexer = state.multiplexer.read().await;
    let security = state.security.read().await;
    if let Some(srv) = multiplexer.find_prompt_server(&name) {
        let fqn = format!("{}/{}", srv, name);
        if !security.is_prompt_allowed_for_role(&srv, &fqn, trusted_role) {
            warn!(
                "🚫 Prompt get blocked by security policy: {} (role: {:?})",
                fqn, trusted_role
            );
            state.metrics.record_event(EventType::Security {
                kind: "blocked_prompt".to_string(),
                target: Some(fqn.clone()),
                detail: Some(format!("role={}", trusted_role.unwrap_or("none"))),
            });
            security.audit_blocked_call(&fqn, "security_policy");
            return JsonRpcResponse::error(
                request.id.clone(),
                -32001,
                &format!("Prompt '{}' is not allowed by security policy", name),
            );
        }
    } else if trusted_role.is_none() && state.config.read().await.security.enable_rbac {
        return JsonRpcResponse::error(
            request.id.clone(),
            -32001,
            &format!("Prompt '{}' is not allowed by security policy", name),
        );
    }

    match multiplexer.get_prompt(&name, &arguments).await {
        Ok(result) => {
            security.audit_access("prompt_get", &name, start.elapsed().as_millis() as u64);
            JsonRpcResponse::success(request.id.clone(), result)
        }
        Err(e) => {
            warn!("Prompt get failed for '{}': {}", name, e);
            JsonRpcResponse::error(
                request.id.clone(),
                error_codes::INVALID_PARAMS,
                &format!("Prompt '{}' not found or get failed: {}", name, e),
            )
        }
    }
}

// ─────────────────────────────────────────────
// Authentication & Rate Limiting Middleware
// ─────────────────────────────────────────────

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::RwLock;
use std::time::Instant;

const MAX_RATE_LIMIT_BUCKETS: usize = 10_000;

/// Simple in-memory rate limiter using token bucket per client IP.
///
/// Includes periodic cleanup of stale entries and a hard bucket cap
/// to prevent unbounded memory growth from transient clients.
pub struct RateLimiter {
    /// Max requests per second (0 = unlimited) — atomic for hot-reload updates
    rps: AtomicU32,
    /// Buckets per client IP
    buckets: RwLock<HashMap<String, TokenBucket>>,
    /// Counter for triggering periodic cleanup
    check_count: std::sync::atomic::AtomicU64,
}

struct TokenBucket {
    tokens: f64,
    last_refill: Instant,
}

impl RateLimiter {
    pub fn new(rps: u32) -> Self {
        Self {
            rps: AtomicU32::new(rps),
            buckets: RwLock::new(HashMap::new()),
            check_count: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub fn set_rps(&self, rps: u32) {
        self.rps.store(rps, Ordering::Relaxed);
    }

    /// Check if a request from this client should be allowed.
    ///
    /// Every 100 checks, stale entries (no activity in >5 min) are
    /// pruned to prevent unbounded memory growth from transient clients.
    pub fn check(&self, client_id: &str) -> bool {
        let current_rps = self.rps.load(Ordering::Relaxed);
        if current_rps == 0 {
            return true; // Unlimited
        }

        // Periodic cleanup: prune stale entries every 100 checks
        let count = self.check_count.fetch_add(1, Ordering::Relaxed);
        if count % 100 == 99 {
            self.cleanup_stale_entries();
        }

        let max_tokens = current_rps as f64 * 2.0; // Allow burst of 2x
        let refill_rate = current_rps as f64;

        if let Ok(mut buckets) = self.buckets.write() {
            let now = Instant::now();
            if !buckets.contains_key(client_id) && buckets.len() >= MAX_RATE_LIMIT_BUCKETS {
                const STALE_THRESHOLD: std::time::Duration = std::time::Duration::from_secs(300);
                buckets.retain(|_, b| now.duration_since(b.last_refill) < STALE_THRESHOLD);
                if buckets.len() >= MAX_RATE_LIMIT_BUCKETS {
                    if let Some(oldest_key) = buckets
                        .iter()
                        .min_by_key(|(_, b)| b.last_refill)
                        .map(|(k, _)| k.clone())
                    {
                        buckets.remove(&oldest_key);
                    }
                }
            }

            let bucket = buckets
                .entry(client_id.to_string())
                .or_insert_with(|| TokenBucket {
                    tokens: max_tokens,
                    last_refill: now,
                });

            // Refill tokens based on elapsed time
            let elapsed = now.duration_since(bucket.last_refill).as_secs_f64();
            bucket.tokens = (bucket.tokens + elapsed * refill_rate).min(max_tokens);
            bucket.last_refill = now;

            // Try to consume a token
            if bucket.tokens >= 1.0 {
                bucket.tokens -= 1.0;
                true
            } else {
                false
            }
        } else {
            true // If lock fails, allow (don't fail closed on internal errors)
        }
    }

    /// Remove client entries that haven't been seen in over 5 minutes.
    /// Prevents unbounded HashMap growth from transient IPs.
    fn cleanup_stale_entries(&self) {
        const STALE_THRESHOLD: std::time::Duration = std::time::Duration::from_secs(300);
        if let Ok(mut buckets) = self.buckets.write() {
            let now = Instant::now();
            let before = buckets.len();
            buckets.retain(|_, bucket| now.duration_since(bucket.last_refill) < STALE_THRESHOLD);
            let removed = before - buckets.len();
            if removed > 0 {
                tracing::debug!("🧹 Rate limiter: pruned {} stale client entries", removed);
            }
        }
    }
}

/// Compute the set of bare tool names exposed by more than one upstream server.
fn colliding_bare_tool_names(all_tools: &[RegisteredTool]) -> std::collections::HashSet<&str> {
    let mut owners: HashMap<&str, &str> = HashMap::new();
    let mut colliding = std::collections::HashSet::new();
    for tool in all_tools {
        match owners.get(tool.definition.name.as_str()) {
            Some(&existing_server) if existing_server != tool.server_name.as_str() => {
                colliding.insert(tool.definition.name.as_str());
            }
            None => {
                owners.insert(tool.definition.name.as_str(), tool.server_name.as_str());
            }
            _ => {}
        }
    }
    colliding
}

/// Format a discovered tool for `mcplex_find_tools`.
/// Emits canonical `server/tool` FQN in `name` when the bare name collides across
/// upstream servers, and always includes `fqn` for unambiguous invocation.
fn format_discovered_tool(tool: &RegisteredTool, is_ambiguous: bool) -> serde_json::Value {
    let callable_name = if is_ambiguous {
        tool.fqn.as_str()
    } else {
        tool.definition.name.as_str()
    };
    serde_json::json!({
        "name": callable_name,
        "fqn": tool.fqn,
        "description": tool.definition.description,
        "inputSchema": tool.definition.input_schema,
        "server": tool.server_name,
    })
}

fn validate_tool_call_params(params: &ToolCallParams) -> Result<(), &'static str> {
    let name = params.name.trim();
    if name.is_empty() {
        return Err("tool name cannot be empty");
    }
    if name.len() > 128 {
        return Err("tool name exceeds 128 characters");
    }
    if !is_valid_tool_name(name) {
        return Err("tool name contains invalid characters");
    }

    if let Some(args) = &params.arguments {
        let payload_size = serde_json::to_vec(args).map(|v| v.len()).unwrap_or(0);
        if payload_size > 65_536 {
            return Err("tool arguments exceed 64KB");
        }
        if json_max_depth(args, 0) > 16 {
            return Err("tool arguments exceed max nesting depth of 16");
        }
    }

    Ok(())
}

fn is_valid_tool_name(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.'))
}

fn json_max_depth(value: &serde_json::Value, depth: usize) -> usize {
    match value {
        serde_json::Value::Array(items) => items
            .iter()
            .map(|v| json_max_depth(v, depth + 1))
            .max()
            .unwrap_or(depth),
        serde_json::Value::Object(map) => map
            .values()
            .map(|v| json_max_depth(v, depth + 1))
            .max()
            .unwrap_or(depth),
        _ => depth,
    }
}

pub(crate) fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }

    let mut diff: u8 = 0;
    for (&x, &y) in a.as_bytes().iter().zip(b.as_bytes().iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn extract_api_key(request: &axum::extract::Request) -> Option<String> {
    request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|s| s.to_string())
        .or_else(|| {
            request
                .headers()
                .get("x-api-key")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
        })
}

pub(crate) fn is_loopback_origin(origin: &str) -> bool {
    let rest = if let Some(r) = origin.strip_prefix("http://") {
        r
    } else if let Some(r) = origin.strip_prefix("https://") {
        r
    } else {
        return false;
    };
    if rest.is_empty() || rest.contains(['/', '?', '#', '@']) {
        return false;
    }
    if let Some(bracket_rest) = rest.strip_prefix("[::1]") {
        if bracket_rest.is_empty() {
            return true;
        }
        return bracket_rest
            .strip_prefix(':')
            .map(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or(false);
    }
    let host = if let Some((h, port)) = rest.split_once(':') {
        if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        h
    } else {
        rest
    };
    matches!(host, "localhost" | "127.0.0.1")
}

pub(crate) fn build_cors_layer(
    allowed_origins: Vec<String>,
    listen_addr: Option<String>,
    state: Arc<AppState>,
) -> CorsLayer {
    use axum::http::{header, HeaderName, Method};
    use tower_http::cors::AllowOrigin;

    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |origin: &HeaderValue, _| {
            let Ok(origin_str) = origin.to_str() else {
                return false;
            };
            if is_loopback_origin(origin_str) {
                return true;
            }
            if let Ok(cfg) = state.config.try_read() {
                if cfg.gateway.cors_origins.iter().any(|o| o == origin_str) {
                    return true;
                }
            } else if allowed_origins.iter().any(|o| o == origin_str) {
                return true;
            }
            if let Some(ref addr) = listen_addr {
                if !addr.starts_with("0.0.0.0")
                    && !addr.starts_with("[::]")
                    && (origin_str == format!("http://{}", addr)
                        || origin_str == format!("https://{}", addr))
                {
                    return true;
                }
            }
            false
        }))
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-api-key"),
        ])
}

async fn gateway_security_headers_middleware(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    headers.insert(
        axum::http::header::X_FRAME_OPTIONS,
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        axum::http::header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        axum::http::header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

/// Combined auth + rate limit middleware (reads keys/roles dynamically for hot-reload)
async fn auth_and_rate_limit_middleware(
    axum::extract::State(app_state): axum::extract::State<Arc<AppState>>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    // Strip any client-supplied role header so it can never be spoofed
    request.headers_mut().remove("x-mcplex-role");

    let path = request.uri().path().to_string();

    // Skip auth for health check
    if path == "/" || path == "/health" {
        return next.run(request).await;
    }

    let (api_key, enabled_keys, config_requires_auth, explicit_opt_out): (
        Option<String>,
        Vec<(String, String)>,
        bool,
        bool,
    ) = {
        let cfg = app_state.config.read().await;
        let keys = cfg
            .api_keys
            .iter()
            .filter(|(_, c)| c.enabled)
            .map(|(k, c)| (k.clone(), c.role.clone()))
            .collect();
        (
            cfg.gateway.api_key.clone(),
            keys,
            cfg.is_gateway_auth_configured(),
            cfg.gateway.require_auth == Some(false),
        )
    };

    if config_requires_auth {
        app_state
            .auth_ever_enabled
            .store(true, std::sync::atomic::Ordering::SeqCst);
    } else if explicit_opt_out {
        app_state
            .auth_ever_enabled
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    // Fail-closed authentication enforcement (GHSA-5q48-rw4j-gm3h):
    // Require valid credentials whenever static `api_key`, any `api_keys` entry (including
    // when all entries are disabled/revoked), `security.enable_rbac`, `gateway.require_auth = true`,
    // or a previously authenticated session latch is active.
    let auth_required = config_requires_auth
        || (!explicit_opt_out
            && app_state
                .auth_ever_enabled
                .load(std::sync::atomic::Ordering::SeqCst));
    let mut trusted_role: Option<String> = None;

    // Check API key(s) in constant time across all configured keys (no early exit)
    if auth_required {
        let provided_key = extract_api_key(&request);
        let mut authorized = false;

        if let Some(ref key) = provided_key {
            for (expected, role) in &enabled_keys {
                if constant_time_eq(key, expected) {
                    authorized = true;
                    trusted_role = Some(role.clone());
                }
            }

            if let Some(ref expected_key) = api_key {
                if constant_time_eq(key, expected_key) {
                    authorized = true;
                }
            }
        }

        if !authorized {
            warn!(
                "🚫 Unauthorized request to {} — invalid or missing API key",
                path
            );
            app_state.metrics.record_event(EventType::Security {
                kind: "auth_denied".to_string(),
                target: Some(path.clone()),
                detail: Some("invalid or missing API key".to_string()),
            });
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Unauthorized — provide API key via Authorization: Bearer <key> or X-API-Key header"
                })),
            )
                .into_response();
        }

        if let Some(role) = trusted_role {
            if let Ok(value) = HeaderValue::from_str(&role) {
                request.headers_mut().insert("x-mcplex-role", value);
            }
        }
    }

    // Rate limiting — key on the real socket address (spoof-proof),
    // not the client-controlled X-Forwarded-For header. Falls back to
    // XFF only when running behind a proxy that strips ConnectInfo.
    let client_id = request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|ci| ci.0.ip().to_string())
        .or_else(|| {
            request
                .headers()
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.split(',').next().unwrap_or(s).trim().to_string())
        })
        .unwrap_or_else(|| "unknown".to_string());

    if !app_state.rate_limiter.check(&client_id) {
        warn!("🚦 Rate limited request from {}", client_id);
        app_state.metrics.record_event(EventType::Security {
            kind: "rate_limited".to_string(),
            target: Some(client_id.clone()),
            detail: None,
        });
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({
                "error": "Rate limit exceeded — try again later"
            })),
        )
            .into_response();
    }

    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_constant_time_eq() {
        assert!(constant_time_eq("secret-key", "secret-key"));
        assert!(!constant_time_eq("secret-key", "secret-kez"));
        assert!(!constant_time_eq("short", "longer-key"));
        assert!(constant_time_eq("", ""));
    }

    #[test]
    fn test_validate_tool_call_params_ok() {
        let params = ToolCallParams {
            name: "github/create_issue".to_string(),
            arguments: Some(serde_json::json!({"title": "hello"})),
        };
        assert!(validate_tool_call_params(&params).is_ok());
    }

    #[test]
    fn test_validate_tool_call_params_rejects_bad_names() {
        for bad in [
            "",
            "   ",
            "tool;rm -rf",
            "a".repeat(200).as_str(),
            "tool\nname",
        ] {
            let params = ToolCallParams {
                name: bad.to_string(),
                arguments: None,
            };
            assert!(
                validate_tool_call_params(&params).is_err(),
                "expected rejection for {:?}",
                bad
            );
        }
    }

    #[test]
    fn test_validate_tool_call_params_rejects_deep_nesting() {
        let mut value = serde_json::json!(1);
        for _ in 0..20 {
            value = serde_json::json!({ "nested": value });
        }
        let params = ToolCallParams {
            name: "tool".to_string(),
            arguments: Some(value),
        };
        assert!(validate_tool_call_params(&params).is_err());
    }

    #[test]
    fn test_validate_tool_call_params_rejects_oversized_args() {
        let big = "x".repeat(70_000);
        let params = ToolCallParams {
            name: "tool".to_string(),
            arguments: Some(serde_json::json!({ "blob": big })),
        };
        assert!(validate_tool_call_params(&params).is_err());
    }

    #[test]
    fn test_is_valid_tool_name() {
        assert!(is_valid_tool_name("github/create_issue"));
        assert!(is_valid_tool_name("my-server.v2/tool_1"));
        assert!(!is_valid_tool_name("tool name"));
        assert!(!is_valid_tool_name("tool<script>"));
    }

    #[test]
    fn test_is_loopback_origin() {
        assert!(is_loopback_origin("http://localhost:3100"));
        assert!(is_loopback_origin("https://127.0.0.1:9090"));
        assert!(is_loopback_origin("http://[::1]:9090"));
        assert!(!is_loopback_origin("http://localhost.evil.com"));
        assert!(!is_loopback_origin("https://evil.com"));
        assert!(!is_loopback_origin("http://127.0.0.1@evil.com"));
    }

    #[test]
    fn test_rate_limiter_caps_buckets() {
        let limiter = RateLimiter::new(10);
        for i in 0..10_500 {
            let _ = limiter.check(&format!("10.0.{}.{}", i / 256, i % 256));
        }
        let len = limiter.buckets.read().unwrap().len();
        assert!(len <= MAX_RATE_LIMIT_BUCKETS);
    }

    fn build_test_app_state(tools: Vec<RegisteredTool>) -> Arc<AppState> {
        let mut config: crate::config::AppConfig =
            toml::from_str("[gateway]\n").expect("minimal config");
        config.router.similarity_threshold = 0.0;
        let security = crate::security::SecurityEngine::new(&config);
        let router = crate::router::create_router(&config);
        let cache = crate::protocol::cache::ToolCache::new(
            config.cache.ttl_seconds,
            config.cache.max_entries,
            config.cache.patterns.clone(),
        );
        let multiplexer = crate::protocol::multiplexer::Multiplexer::from_tools_for_test(tools);

        let initial_gateway_auth = config.is_gateway_auth_configured();
        let initial_dashboard_auth = config.is_dashboard_auth_configured();

        Arc::new(AppState {
            config: tokio::sync::RwLock::new(config),
            metrics: crate::observe::metrics::MetricsCollector::new(),
            multiplexer: tokio::sync::RwLock::new(multiplexer),
            security: tokio::sync::RwLock::new(security),
            router: tokio::sync::RwLock::new(router),
            cache,
            rate_limiter: Arc::new(RateLimiter::new(0)),
            agentlens: None,
            auth_ever_enabled: std::sync::atomic::AtomicBool::new(initial_gateway_auth),
            dashboard_auth_ever_enabled: std::sync::atomic::AtomicBool::new(
                initial_dashboard_auth,
            ),
        })
    }

    #[tokio::test]
    async fn test_find_tools_disambiguates_colliding_bare_names() {
        let tools = vec![
            RegisteredTool::new(
                ToolDefinition {
                    name: "get_user".to_string(),
                    description: Some("Get GitHub user profile".to_string()),
                    input_schema: None,
                },
                "github",
            ),
            RegisteredTool::new(
                ToolDefinition {
                    name: "get_user".to_string(),
                    description: Some("Get Ops directory user".to_string()),
                    input_schema: None,
                },
                "ops",
            ),
            RegisteredTool::new(
                ToolDefinition {
                    name: "create_issue".to_string(),
                    description: Some("Create a GitHub issue".to_string()),
                    input_schema: None,
                },
                "github",
            ),
        ];
        let state = build_test_app_state(tools);

        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(serde_json::json!(1)),
            method: "tools/call".to_string(),
            params: Some(serde_json::json!({
                "name": "mcplex_find_tools",
                "arguments": { "query": "get user" }
            })),
        };

        let resp = handle_mcp_request(State(Arc::clone(&state)), HeaderMap::new(), Json(req)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("read body");
        let rpc: JsonRpcResponse = serde_json::from_slice(&bytes).expect("parse rpc");
        let text = rpc.result.unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        let payload: serde_json::Value = serde_json::from_str(&text).expect("parse tool results");
        let returned_tools = payload["tools"].as_array().expect("tools array");

        let names: Vec<&str> = returned_tools
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        let fqns: Vec<&str> = returned_tools
            .iter()
            .filter_map(|t| t["fqn"].as_str())
            .collect();

        assert!(names.contains(&"github/get_user"), "got {:?}", names);
        assert!(names.contains(&"ops/get_user"), "got {:?}", names);
        assert!(!names.contains(&"get_user"), "bare colliding name leaked");
        assert!(fqns.contains(&"github/get_user"));
        assert!(fqns.contains(&"ops/get_user"));

        // Non-colliding tool retains bare name and still includes canonical fqn
        let unique_req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(serde_json::json!(2)),
            method: "tools/call".to_string(),
            params: Some(serde_json::json!({
                "name": "mcplex_find_tools",
                "arguments": { "query": "create issue" }
            })),
        };
        let unique_resp =
            handle_mcp_request(State(state), HeaderMap::new(), Json(unique_req)).await;
        let unique_bytes = axum::body::to_bytes(unique_resp.into_body(), usize::MAX)
            .await
            .expect("read body");
        let unique_rpc: JsonRpcResponse = serde_json::from_slice(&unique_bytes).expect("parse rpc");
        let unique_text = unique_rpc.result.unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        let unique_payload: serde_json::Value =
            serde_json::from_str(&unique_text).expect("parse tool results");
        let unique_tools = unique_payload["tools"].as_array().expect("tools array");
        assert_eq!(unique_tools[0]["name"].as_str(), Some("create_issue"));
        assert_eq!(unique_tools[0]["fqn"].as_str(), Some("github/create_issue"));
    }

    #[tokio::test]
    async fn test_jsonrpc_notifications_return_202_accepted_empty_body() {
        let state = build_test_app_state(vec![]);

        for method in [
            "notifications/initialized",
            "initialized",
            "notifications/cancelled",
        ] {
            let notif = JsonRpcRequest {
                jsonrpc: "2.0".to_string(),
                id: None,
                method: method.to_string(),
                params: None,
            };
            let resp =
                handle_mcp_request(State(Arc::clone(&state)), HeaderMap::new(), Json(notif)).await;
            assert_eq!(
                resp.status(),
                StatusCode::ACCEPTED,
                "expected 202 Accepted for notification '{}'",
                method
            );
            let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .expect("read notification body");
            assert!(
                bytes.is_empty(),
                "expected empty body for notification '{}', got {:?}",
                method,
                bytes
            );
        }

        // Requests with an id still return 200 OK with JSON-RPC payload
        let ping = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: Some(serde_json::json!(42)),
            method: "ping".to_string(),
            params: None,
        };
        let ping_resp = handle_mcp_request(State(state), HeaderMap::new(), Json(ping)).await;
        assert_eq!(ping_resp.status(), StatusCode::OK);
        let ping_bytes = axum::body::to_bytes(ping_resp.into_body(), usize::MAX)
            .await
            .expect("read ping body");
        let rpc: JsonRpcResponse = serde_json::from_slice(&ping_bytes).expect("parse ping rpc");
        assert_eq!(rpc.id, Some(serde_json::json!(42)));
        assert!(rpc.error.is_none());
    }

    fn build_gated_test_router(state: Arc<AppState>) -> Router {
        Router::new()
            .route("/", get(health_check))
            .route("/health", get(health_check))
            .route("/mcp", post(handle_mcp_request))
            .route("/sse", get(handle_sse))
            .layer(axum::middleware::from_fn_with_state(
                Arc::clone(&state),
                auth_and_rate_limit_middleware,
            ))
            .with_state(state)
    }

    fn mcp_init_http_request(bearer: Option<&str>) -> axum::http::Request<axum::body::Body> {
        let payload = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "security-repro", "version": "1.0" }
            }
        });
        let mut builder = axum::http::Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json");
        if let Some(tok) = bearer {
            builder = builder.header("authorization", format!("Bearer {}", tok));
        }
        builder
            .body(axum::body::Body::from(payload.to_string()))
            .expect("build request")
    }

    #[tokio::test]
    async fn revoking_last_enabled_api_key_preserves_401_on_mcp_and_sse() {
        use tower::ServiceExt;

        let state = build_test_app_state(vec![]);
        {
            let mut cfg = state.config.write().await;
            cfg.gateway.api_key = None;
            cfg.security.enable_rbac = false;
            cfg.api_keys.insert(
                "sk-managed-1".to_string(),
                crate::config::ApiKeyConfig {
                    role: "developer".to_string(),
                    description: "sole managed key".to_string(),
                    enabled: true,
                },
            );
            state
                .auth_ever_enabled
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let app = build_gated_test_router(Arc::clone(&state));

        // 1. Baseline: unauthenticated request is rejected with 401, valid key succeeds with 200.
        let unauth_before = app
            .clone()
            .oneshot(mcp_init_http_request(None))
            .await
            .expect("oneshot");
        assert_eq!(unauth_before.status(), StatusCode::UNAUTHORIZED);

        let auth_before = app
            .clone()
            .oneshot(mcp_init_http_request(Some("sk-managed-1")))
            .await
            .expect("oneshot");
        assert_eq!(auth_before.status(), StatusCode::OK);

        // 2. Revoke the final enabled managed key (no static gateway.api_key configured).
        {
            let mut cfg = state.config.write().await;
            cfg.api_keys.get_mut("sk-managed-1").unwrap().enabled = false;
        }

        // 3. Unauthenticated /mcp, revoked-key /mcp, and unauthenticated /sse MUST remain 401.
        let unauth_after = app
            .clone()
            .oneshot(mcp_init_http_request(None))
            .await
            .expect("oneshot");
        assert_eq!(
            unauth_after.status(),
            StatusCode::UNAUTHORIZED,
            "disabling the last managed key must fail closed with 401"
        );

        let revoked_key_after = app
            .clone()
            .oneshot(mcp_init_http_request(Some("sk-managed-1")))
            .await
            .expect("oneshot");
        assert_eq!(revoked_key_after.status(), StatusCode::UNAUTHORIZED);

        let sse_after = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("GET")
                    .uri("/sse")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .expect("oneshot");
        assert_eq!(sse_after.status(), StatusCode::UNAUTHORIZED);

        // Health endpoint remains reachable for liveness probes.
        let health_resp = app
            .oneshot(
                axum::http::Request::builder()
                    .method("GET")
                    .uri("/health")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .expect("oneshot");
        assert_eq!(health_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn booting_with_all_api_keys_disabled_still_requires_auth() {
        use tower::ServiceExt;

        let state = build_test_app_state(vec![]);
        {
            let mut cfg = state.config.write().await;
            cfg.gateway.api_key = None;
            cfg.api_keys.insert(
                "sk-pre-disabled".to_string(),
                crate::config::ApiKeyConfig {
                    role: "developer".to_string(),
                    description: "disabled before boot".to_string(),
                    enabled: false,
                },
            );
        }
        let app = build_gated_test_router(state);
        let resp = app
            .oneshot(mcp_init_http_request(None))
            .await
            .expect("oneshot");
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn hot_reload_removing_all_api_keys_stays_fail_closed_unless_explicitly_disabled() {
        use tower::ServiceExt;

        let state = build_test_app_state(vec![]);
        {
            let mut cfg = state.config.write().await;
            cfg.api_keys.insert(
                "sk-temp".to_string(),
                crate::config::ApiKeyConfig {
                    role: "developer".to_string(),
                    description: String::new(),
                    enabled: true,
                },
            );
        }
        let app = build_gated_test_router(Arc::clone(&state));

        // Latch auth active on first request
        let ok_resp = app
            .clone()
            .oneshot(mcp_init_http_request(Some("sk-temp")))
            .await
            .expect("oneshot");
        assert_eq!(ok_resp.status(), StatusCode::OK);

        // Simulate hot-reload where operator deleted the entire [api_keys] table
        {
            let mut cfg = state.config.write().await;
            cfg.api_keys.clear();
        }
        let after_delete = app
            .clone()
            .oneshot(mcp_init_http_request(None))
            .await
            .expect("oneshot");
        assert_eq!(
            after_delete.status(),
            StatusCode::UNAUTHORIZED,
            "removing all keys on hot-reload must stay latched fail-closed"
        );

        // Explicit gateway.require_auth = false opts out cleanly when zero keys & RBAC=false
        {
            let mut cfg = state.config.write().await;
            cfg.gateway.require_auth = Some(false);
        }
        let explicit_open = app
            .oneshot(mcp_init_http_request(None))
            .await
            .expect("oneshot");
        assert_eq!(explicit_open.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn rbac_enabled_without_keys_requires_http_auth_401() {
        use tower::ServiceExt;

        let state = build_test_app_state(vec![]);
        {
            let mut cfg = state.config.write().await;
            cfg.gateway.api_key = None;
            cfg.api_keys.clear();
            cfg.security.enable_rbac = true;
        }
        let app = build_gated_test_router(state);
        let resp = app
            .oneshot(mcp_init_http_request(None))
            .await
            .expect("oneshot");
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn dashboard_hot_reload_removing_dashboard_api_key_stays_fail_closed() {
        use tower::ServiceExt;

        let state = build_test_app_state(vec![]);
        {
            let mut cfg = state.config.write().await;
            cfg.gateway.dashboard_api_key = Some("dash-secret".to_string());
        }

        let dash_app = Router::new()
            .route("/", get(|| async { "shell" }))
            .route("/api/metrics", get(|| async { "metrics" }))
            .layer(axum::middleware::from_fn_with_state(
                Arc::clone(&state),
                crate::observe::dashboard::dashboard_auth_middleware,
            ))
            .with_state(Arc::clone(&state));

        let authed = dash_app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/metrics")
                    .header("authorization", "Bearer dash-secret")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(authed.status(), StatusCode::OK);

        // Simulate hot-reload clearing dashboard_api_key
        {
            let mut cfg = state.config.write().await;
            cfg.gateway.dashboard_api_key = None;
        }

        let unauthed_after = dash_app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/metrics")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauthed_after.status(), StatusCode::UNAUTHORIZED);

        let shell_still_loads = dash_app
            .oneshot(
                axum::http::Request::builder()
                    .uri("/")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(shell_still_loads.status(), StatusCode::OK);
    }
}
