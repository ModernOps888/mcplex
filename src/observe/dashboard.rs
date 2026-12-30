// MCPlex — Dashboard Server
// Built-in web dashboard for real-time observability

use axum::{
    extract::State,
    http::HeaderValue,
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use std::sync::Arc;
use tracing::{info, warn};

use crate::protocol::transport::{build_cors_layer, constant_time_eq, extract_api_key};
use crate::AppState;
// v0.4.0: Import export module to wire up previously-dead Prometheus endpoint
use crate::observe::export;

/// Dashboard server
pub struct DashboardServer;

impl DashboardServer {
    pub(crate) fn build_router(
        state: Arc<AppState>,
        cors_origins: Vec<String>,
        addr: Option<String>,
    ) -> Router {
        Router::new()
            .route("/", get(serve_dashboard))
            .route("/favicon.svg", get(serve_favicon_svg))
            .route("/favicon.ico", get(serve_favicon_ico))
            .route("/api/metrics", get(api_metrics))
            .route("/api/tools", get(api_tools))
            .route("/api/servers", get(api_servers))
            .route("/api/events", get(api_events))
            .route("/api/config", get(api_config))
            // v0.4.0: Prometheus-compatible metrics endpoint (was defined but never mounted)
            .route("/api/prometheus", get(api_prometheus))
            .layer(axum::middleware::from_fn_with_state(
                Arc::clone(&state),
                dashboard_auth_middleware,
            ))
            .layer(axum::middleware::from_fn(
                dashboard_security_headers_middleware,
            ))
            .layer(build_cors_layer(cors_origins, addr, Arc::clone(&state)))
            .with_state(state)
    }

    /// Start the dashboard HTTP server
    pub async fn start(addr: &str, state: Arc<AppState>) -> anyhow::Result<()> {
        let (has_key, cors_origins) = {
            let cfg = state.config.read().await;
            (
                cfg.gateway.dashboard_api_key.is_some(),
                cfg.gateway.cors_origins.clone(),
            )
        };

        if !has_key {
            warn!(
                "📊 Dashboard has no api_key configured — it is unauthenticated. \
                 Bind it to localhost only, or set gateway.dashboard_api_key."
            );
        }

        let app = Self::build_router(state, cors_origins, Some(addr.to_string()));

        let listener = tokio::net::TcpListener::bind(addr).await?;
        info!("📊 Dashboard server started on {}", addr);
        axum::serve(listener, app).await?;

        Ok(())
    }
}

async fn dashboard_security_headers_middleware(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'",
        ),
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

fn is_public_dashboard_asset(path: &str) -> bool {
    path == "/" || path == "/favicon.svg" || path == "/favicon.ico"
}

/// Gate dashboard `/api/*` routes behind `gateway.dashboard_api_key` when configured.
/// Reads the key dynamically from `state.config` so hot-reload rotations take effect immediately,
/// and latches `dashboard_auth_ever_enabled` so accidentally deleting `dashboard_api_key` during
/// a hot-reload fails closed with HTTP 401 instead of exposing `/api/*` unauthenticated.
/// Exempt `GET /` and static brand favicon routes (`/favicon.svg`, `/favicon.ico`) so a browser
/// can load the UI shell and tab icon before prompting for the key.
pub(crate) async fn dashboard_auth_middleware(
    State(state): State<Arc<AppState>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if is_public_dashboard_asset(request.uri().path()) {
        return next.run(request).await;
    }

    let expected_key = state.config.read().await.gateway.dashboard_api_key.clone();
    if expected_key.is_some() {
        state
            .dashboard_auth_ever_enabled
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    let auth_required = expected_key.is_some()
        || state
            .dashboard_auth_ever_enabled
            .load(std::sync::atomic::Ordering::SeqCst);
    if !auth_required {
        return next.run(request).await;
    }

    let authorized = match (extract_api_key(&request), expected_key.as_deref()) {
        (Some(provided), Some(expected)) => constant_time_eq(&provided, expected),
        _ => false,
    };

    if !authorized {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "Unauthorized - provide dashboard API key via Authorization: Bearer <key> or X-API-Key header"
            })),
        )
            .into_response();
    }

    next.run(request).await
}

/// Serve the dashboard HTML
async fn serve_dashboard() -> impl IntoResponse {
    Html(DASHBOARD_HTML.replace("__MCPLEX_VERSION__", env!("CARGO_PKG_VERSION")))
}

/// Serve the vector SVG brand favicon
async fn serve_favicon_svg() -> impl IntoResponse {
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "image/svg+xml; charset=utf-8",
            ),
            (axum::http::header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FAVICON_SVG,
    )
}

/// Serve the multi-resolution ICO brand favicon fallback
async fn serve_favicon_ico() -> impl IntoResponse {
    (
        [
            (axum::http::header::CONTENT_TYPE, "image/x-icon"),
            (axum::http::header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FAVICON_ICO,
    )
}

/// API: Get all metrics
async fn api_metrics(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(state.metrics.get_dashboard_data())
}

/// API: Get tool statistics
async fn api_tools(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let stats = state.metrics.get_tool_stats();
    let tools: Vec<serde_json::Value> = stats
        .values()
        .map(|s| {
            serde_json::json!({
                "name": s.name,
                "invocations": s.invocation_count,
                "successes": s.success_count,
                "errors": s.error_count,
                "avg_ms": format!("{:.1}", s.avg_duration_ms()),
                "p50_ms": s.p50(),
                "p95_ms": s.p95(),
                "p99_ms": s.p99(),
            })
        })
        .collect();
    Json(serde_json::json!({ "tools": tools }))
}

/// API: Get server statuses
async fn api_servers(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let multiplexer = state.multiplexer.read().await;
    Json(serde_json::json!({
        "servers": multiplexer.get_server_statuses()
    }))
}

/// API: Get recent events
async fn api_events(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let events = state.metrics.get_recent_events(100);
    Json(serde_json::json!({ "events": events }))
}

/// API: Get current configuration (sanitized)
async fn api_config(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let config = state.config.read().await;
    Json(serde_json::json!({
        "gateway": {
            "listen": config.gateway.listen,
            "dashboard": config.gateway.dashboard,
            "hot_reload": config.gateway.hot_reload,
        },
        "router": {
            "strategy": format!("{:?}", config.router.strategy),
            "top_k": config.router.top_k,
            "similarity_threshold": config.router.similarity_threshold,
        },
        "security": {
            "rbac_enabled": config.security.enable_rbac,
            "audit_enabled": config.security.enable_audit_log,
        },
        "servers_count": config.servers.len(),
    }))
}

/// API: Prometheus-compatible metrics export
/// v0.4.0: This endpoint was defined in export.rs but never mounted.
/// Returns metrics in Prometheus text exposition format for scraping.
async fn api_prometheus(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let metrics = export::prometheus_metrics(&state);
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; charset=utf-8",
        )],
        metrics,
    )
}

/// Embedded brand favicons matching the dashboard header logo
const FAVICON_SVG: &str = include_str!("assets/favicon.svg");
const FAVICON_ICO: &[u8] = include_bytes!("assets/favicon.ico");

/// Embedded dashboard HTML — single page, no build step needed
const DASHBOARD_HTML: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>MCPlex Dashboard — MCP Smart Gateway</title>
    <link rel="icon" href="/favicon.ico" sizes="32x32">
    <link rel="icon" href="/favicon.svg" type="image/svg+xml">
    <style>
        :root {
            --bg-primary: #05080f;
            --bg-secondary: #0c1220;
            --bg-card: rgba(15, 23, 42, 0.6);
            --bg-card-hover: rgba(22, 33, 55, 0.8);
            --bg-glass: rgba(15, 23, 42, 0.45);
            --border: rgba(56, 72, 104, 0.35);
            --border-glow: rgba(6, 182, 212, 0.25);
            --text-primary: #f1f5f9;
            --text-secondary: #94a3b8;
            --text-muted: #5a6a82;
            --accent: #06b6d4;
            --accent-2: #8b5cf6;
            --accent-glow: rgba(6, 182, 212, 0.15);
            --accent-glow-strong: rgba(6, 182, 212, 0.4);
            --success: #10b981;
            --success-glow: rgba(16, 185, 129, 0.15);
            --warning: #f59e0b;
            --error: #ef4444;
            --error-glow: rgba(239, 68, 68, 0.15);
            --gradient-brand: linear-gradient(135deg, #06b6d4, #8b5cf6, #ec4899);
            --gradient-success: linear-gradient(135deg, #10b981, #06b6d4);
            --gradient-card: linear-gradient(135deg, rgba(6, 182, 212, 0.05), rgba(139, 92, 246, 0.05));
            --shadow-card: 0 4px 24px rgba(0, 0, 0, 0.3), 0 1px 2px rgba(0, 0, 0, 0.2);
            --shadow-glow: 0 0 30px rgba(6, 182, 212, 0.12);
            --radius: 16px;
            --radius-sm: 10px;
        }
        * { margin: 0; padding: 0; box-sizing: border-box; }
        body {
            font-family: system-ui, -apple-system, 'Segoe UI', Roboto, Helvetica, Arial, sans-serif;
            background: var(--bg-primary);
            color: var(--text-primary);
            min-height: 100vh;
            overflow-x: hidden;
        }
        /* ─── Animated background ─── */
        body::before {
            content: '';
            position: fixed;
            top: 0; left: 0; right: 0; bottom: 0;
            background:
                radial-gradient(ellipse 80% 60% at 20% 10%, rgba(6, 182, 212, 0.07) 0%, transparent 60%),
                radial-gradient(ellipse 60% 50% at 80% 80%, rgba(139, 92, 246, 0.06) 0%, transparent 60%),
                radial-gradient(ellipse 50% 40% at 50% 50%, rgba(236, 72, 153, 0.03) 0%, transparent 60%);
            pointer-events: none;
            z-index: 0;
            animation: bgShift 20s ease-in-out infinite;
        }
        @keyframes bgShift {
            0%, 100% { opacity: 1; }
            50% { opacity: 0.7; }
        }
        /* ─── Header ─── */
        .header {
            position: relative;
            z-index: 1;
            background: var(--bg-secondary);
            border-bottom: 1px solid var(--border);
            padding: 0.875rem 2rem;
            display: flex;
            align-items: center;
            justify-content: space-between;
            backdrop-filter: blur(24px);
            -webkit-backdrop-filter: blur(24px);
        }
        .header::after {
            content: '';
            position: absolute;
            bottom: 0; left: 0; right: 0;
            height: 1px;
            background: var(--gradient-brand);
            opacity: 0.4;
        }
        .header-left {
            display: flex;
            align-items: center;
            gap: 1rem;
        }
        .logo {
            width: 36px; height: 36px;
            background: var(--gradient-brand);
            border-radius: 10px;
            display: flex;
            align-items: center;
            justify-content: center;
            font-size: 1.1rem;
            box-shadow: 0 2px 12px rgba(6, 182, 212, 0.25);
        }
        .header h1 {
            font-size: 1.25rem;
            font-weight: 700;
            letter-spacing: -0.02em;
        }
        .header h1 span {
            background: var(--gradient-brand);
            -webkit-background-clip: text;
            -webkit-text-fill-color: transparent;
            background-clip: text;
        }
        .header .version {
            font-size: 0.7rem;
            color: var(--text-muted);
            background: rgba(56, 72, 104, 0.25);
            padding: 0.15rem 0.45rem;
            border-radius: 6px;
            font-family: 'JetBrains Mono', monospace;
            font-weight: 500;
        }
        .header-right {
            display: flex;
            align-items: center;
            gap: 1.5rem;
        }
        .status-pill {
            display: flex;
            align-items: center;
            gap: 0.5rem;
            color: var(--success);
            font-size: 0.8rem;
            font-weight: 500;
            background: var(--success-glow);
            padding: 0.35rem 0.85rem;
            border-radius: 20px;
            border: 1px solid rgba(16, 185, 129, 0.2);
        }
        .status-dot {
            width: 7px; height: 7px;
            background: var(--success);
            border-radius: 50%;
            box-shadow: 0 0 8px rgba(16, 185, 129, 0.6);
            animation: dotPulse 2s ease-in-out infinite;
        }
        @keyframes dotPulse {
            0%, 100% { box-shadow: 0 0 6px rgba(16,185,129,0.6); transform: scale(1); }
            50% { box-shadow: 0 0 14px rgba(16,185,129,0.9); transform: scale(1.2); }
        }
        .refresh-hint {
            color: var(--text-muted);
            font-size: 0.7rem;
            font-family: 'JetBrains Mono', monospace;
        }
        /* ─── Container ─── */
        .container {
            position: relative;
            z-index: 1;
            max-width: 1440px;
            margin: 0 auto;
            padding: 1.5rem;
        }
        /* ─── Metric Cards ─── */
        .metrics-grid {
            display: grid;
            grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
            gap: 1rem;
            margin-bottom: 1.5rem;
        }
        @media (max-width: 1200px) {
            .metrics-grid { grid-template-columns: repeat(3, 1fr); }
        }
        @media (max-width: 700px) {
            .metrics-grid { grid-template-columns: repeat(2, 1fr); }
        }
        .metric-card {
            position: relative;
            background: var(--bg-glass);
            backdrop-filter: blur(16px);
            -webkit-backdrop-filter: blur(16px);
            border: 1px solid var(--border);
            border-radius: var(--radius);
            padding: 1.3rem 1.4rem;
            transition: all 0.35s cubic-bezier(0.25, 0.46, 0.45, 0.94);
            overflow: hidden;
            box-shadow: var(--shadow-card);
        }
        .metric-card::before {
            content: '';
            position: absolute;
            top: 0; left: 0; right: 0;
            height: 2px;
            background: var(--gradient-brand);
            opacity: 0;
            transition: opacity 0.35s;
        }
        .metric-card:hover {
            background: var(--bg-card-hover);
            border-color: var(--border-glow);
            box-shadow: var(--shadow-card), var(--shadow-glow);
            transform: translateY(-2px);
        }
        .metric-card:hover::before { opacity: 1; }
        .metric-card .icon {
            font-size: 1.3rem;
            margin-bottom: 0.75rem;
            display: inline-block;
        }
        .metric-card .label {
            font-size: 0.7rem;
            color: var(--text-muted);
            text-transform: uppercase;
            letter-spacing: 0.08em;
            font-weight: 600;
            margin-bottom: 0.5rem;
        }
        .metric-card .value {
            font-size: 2rem;
            font-weight: 800;
            color: var(--text-primary);
            line-height: 1;
            letter-spacing: -0.03em;
            font-variant-numeric: tabular-nums;
        }
        .metric-card .subtext {
            font-size: 0.7rem;
            color: var(--text-muted);
            margin-top: 0.4rem;
            font-weight: 500;
        }
        .metric-card.accent .value { color: var(--accent); }
        .metric-card.success .value {
            background: var(--gradient-success);
            -webkit-background-clip: text;
            -webkit-text-fill-color: transparent;
            background-clip: text;
        }
        .metric-card.warning .value { color: var(--warning); }
        .metric-card.error .value { color: var(--error); }
        .metric-card.highlight {
            background: var(--gradient-card);
            border-color: rgba(6, 182, 212, 0.15);
        }
        .metric-card.highlight .value {
            font-size: 2.25rem;
            background: var(--gradient-success);
            -webkit-background-clip: text;
            -webkit-text-fill-color: transparent;
            background-clip: text;
        }
        /* ─── Sections ─── */
        .section {
            background: var(--bg-glass);
            backdrop-filter: blur(16px);
            -webkit-backdrop-filter: blur(16px);
            border: 1px solid var(--border);
            border-radius: var(--radius);
            margin-bottom: 1.5rem;
            overflow: hidden;
            box-shadow: var(--shadow-card);
            transition: border-color 0.3s;
        }
        .section:hover {
            border-color: rgba(56, 72, 104, 0.5);
        }
        .section-header {
            padding: 1rem 1.5rem;
            border-bottom: 1px solid var(--border);
            font-weight: 600;
            font-size: 0.9rem;
            display: flex;
            align-items: center;
            gap: 0.6rem;
            letter-spacing: -0.01em;
        }
        .section-header .count {
            font-size: 0.7rem;
            font-weight: 600;
            color: var(--accent);
            background: var(--accent-glow);
            padding: 0.15rem 0.5rem;
            border-radius: 10px;
            font-family: 'JetBrains Mono', monospace;
            margin-left: auto;
        }
        /* ─── Tables ─── */
        table { width: 100%; border-collapse: collapse; }
        th, td {
            padding: 0.7rem 1.25rem;
            text-align: left;
            border-bottom: 1px solid rgba(56, 72, 104, 0.2);
        }
        th {
            color: var(--text-muted);
            font-size: 0.68rem;
            text-transform: uppercase;
            letter-spacing: 0.06em;
            font-weight: 600;
            background: rgba(0, 0, 0, 0.15);
        }
        td {
            font-size: 0.85rem;
            font-variant-numeric: tabular-nums;
        }
        tr { transition: background 0.15s; }
        tr:hover { background: rgba(6, 182, 212, 0.04); }
        tbody tr:last-child td { border-bottom: none; }
        td strong {
            font-weight: 600;
            color: var(--text-primary);
        }
        .mono {
            font-family: 'JetBrains Mono', monospace;
            font-size: 0.8rem;
        }
        /* ─── Badges ─── */
        .badge {
            display: inline-flex;
            align-items: center;
            gap: 0.3rem;
            padding: 0.2rem 0.6rem;
            border-radius: 8px;
            font-size: 0.72rem;
            font-weight: 600;
            letter-spacing: 0.01em;
        }
        .badge-success {
            background: var(--success-glow);
            color: var(--success);
            border: 1px solid rgba(16, 185, 129, 0.15);
        }
        .badge-error {
            background: var(--error-glow);
            color: var(--error);
            border: 1px solid rgba(239, 68, 68, 0.15);
        }
        .badge-info {
            background: var(--accent-glow);
            color: var(--accent);
            border: 1px solid rgba(6, 182, 212, 0.15);
        }
        .badge-warning {
            background: rgba(245, 158, 11, 0.12);
            color: var(--warning);
            border: 1px solid rgba(245, 158, 11, 0.15);
        }
        .badge-dot {
            width: 5px; height: 5px;
            border-radius: 50%;
            background: currentColor;
        }
        /* ─── Event Feed ─── */
        .event-feed {
            max-height: 420px;
            overflow-y: auto;
            padding: 0.375rem;
        }
        .event-item {
            display: grid;
            grid-template-columns: 72px 110px 1fr;
            align-items: center;
            gap: 0.5rem;
            padding: 0.55rem 1rem;
            border-radius: var(--radius-sm);
            margin-bottom: 2px;
            font-size: 0.8rem;
            transition: background 0.15s;
        }
        .event-item:hover { background: rgba(6, 182, 212, 0.04); }
        .event-time {
            color: var(--text-muted);
            font-family: 'JetBrains Mono', monospace;
            font-size: 0.72rem;
        }
        .event-type {
            font-weight: 600;
            font-size: 0.78rem;
        }
        .event-detail {
            color: var(--text-secondary);
            font-size: 0.8rem;
            white-space: nowrap;
            overflow: hidden;
            text-overflow: ellipsis;
        }
        .event-detail .latency {
            font-family: 'JetBrains Mono', monospace;
            font-size: 0.72rem;
            color: var(--text-muted);
            background: rgba(56, 72, 104, 0.2);
            padding: 0.1rem 0.35rem;
            border-radius: 4px;
        }
        .event-detail .save-tag {
            color: var(--success);
            font-weight: 500;
        }
        /* ─── Grid ─── */
        .grid-2 {
            display: grid;
            grid-template-columns: 1fr 1fr;
            gap: 1.5rem;
        }
        @media (max-width: 900px) {
            .grid-2 { grid-template-columns: 1fr; }
        }
        /* ─── Scrollbar ─── */
        ::-webkit-scrollbar { width: 5px; }
        ::-webkit-scrollbar-track { background: transparent; }
        ::-webkit-scrollbar-thumb { background: var(--border); border-radius: 4px; }
        ::-webkit-scrollbar-thumb:hover { background: var(--text-muted); }
        /* ─── Animations ─── */
        @keyframes fadeSlideIn {
            from { opacity: 0; transform: translateY(8px); }
            to   { opacity: 1; transform: translateY(0); }
        }
        .metric-card, .section {
            animation: fadeSlideIn 0.4s ease-out backwards;
        }
        .metrics-grid .metric-card:nth-child(1) { animation-delay: 0.05s; }
        .metrics-grid .metric-card:nth-child(2) { animation-delay: 0.1s; }
        .metrics-grid .metric-card:nth-child(3) { animation-delay: 0.15s; }
        .metrics-grid .metric-card:nth-child(4) { animation-delay: 0.2s; }
        .metrics-grid .metric-card:nth-child(5) { animation-delay: 0.25s; }
        .grid-2 .section:nth-child(1) { animation-delay: 0.3s; }
        .grid-2 .section:nth-child(2) { animation-delay: 0.35s; }
        .container > .section:last-child { animation-delay: 0.4s; }
        /* ─── Empty state ─── */
        .empty-state {
            text-align: center;
            color: var(--text-muted);
            padding: 2.5rem 1rem;
            font-size: 0.85rem;
        }
        .empty-state .empty-icon {
            font-size: 1.5rem;
            margin-bottom: 0.5rem;
            opacity: 0.5;
        }
        /* ─── Ecosystem footer ─── */
        .eco-footer {
            position: relative;
            z-index: 1;
            padding: 0.75rem 2rem;
            border-top: 1px solid var(--border);
            display: flex;
            align-items: center;
            justify-content: space-between;
            background: var(--bg-secondary);
            font-size: 0.72rem;
            color: var(--text-muted);
        }
        .eco-links {
            display: flex;
            align-items: center;
            gap: 1.5rem;
        }
        .eco-link {
            display: flex;
            align-items: center;
            gap: 0.35rem;
            color: var(--text-muted);
            text-decoration: none;
            transition: color 0.2s;
        }
        .eco-link:hover { color: var(--accent); }
        /* ─── Models grid ─── */
        .models-grid {
            display: grid;
            grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
            gap: 0.5rem;
            padding: 0.75rem 1.25rem 1rem;
        }
        .model-row {
            display: flex;
            align-items: center;
            gap: 0.5rem;
            font-size: 0.8rem;
            padding: 0.35rem 0.5rem;
            border-radius: 8px;
            transition: background 0.15s;
        }
        .model-row:hover { background: rgba(6, 182, 212, 0.04); }
        .model-provider {
            font-size: 0.65rem;
            font-weight: 700;
            text-transform: uppercase;
            letter-spacing: 0.06em;
            padding: 0.1rem 0.4rem;
            border-radius: 5px;
            min-width: 68px;
            text-align: center;
        }
        .mp-openai  { background: rgba(16,185,129,0.12); color: #10b981; }
        .mp-anthropic { background: rgba(245,158,11,0.12); color: #f59e0b; }
        .mp-google  { background: rgba(59,130,246,0.12); color: #3b82f6; }
        .mp-deepseek { background: rgba(6,182,212,0.12); color: #06b6d4; }
        .mono, .header .version, .refresh-hint, .section-header .count, .event-time, .event-detail .latency {
            font-family: ui-monospace, 'Cascadia Code', 'JetBrains Mono', Consolas, monospace;
        }
        .auth-btn {
            background: rgba(56, 72, 104, 0.25);
            color: var(--text-secondary);
            border: 1px solid var(--border);
            border-radius: 16px;
            padding: 0.3rem 0.75rem;
            font-size: 0.75rem;
            font-weight: 600;
            cursor: pointer;
            transition: all 0.2s;
        }
        .auth-btn:hover { color: var(--text-primary); border-color: var(--accent); }
        .auth-banner {
            position: relative;
            z-index: 2;
            background: rgba(245, 158, 11, 0.1);
            border-bottom: 1px solid rgba(245, 158, 11, 0.3);
            padding: 0.65rem 2rem;
            display: none;
            align-items: center;
            gap: 0.75rem;
            flex-wrap: wrap;
            font-size: 0.82rem;
            color: var(--text-primary);
        }
        .auth-banner.visible { display: flex; }
        .auth-input {
            background: var(--bg-secondary);
            border: 1px solid var(--border);
            color: var(--text-primary);
            border-radius: 8px;
            padding: 0.35rem 0.75rem;
            font-size: 0.8rem;
            min-width: 240px;
            outline: none;
        }
        .auth-input:focus { border-color: var(--accent); }
        .auth-submit {
            background: var(--accent);
            color: #05080f;
            border: none;
            border-radius: 8px;
            padding: 0.38rem 0.85rem;
            font-size: 0.78rem;
            font-weight: 700;
            cursor: pointer;
        }
        .mp-xai     { background: rgba(139,92,246,0.12); color: #8b5cf6; }
        .mp-meta    { background: rgba(236,72,153,0.12); color: #ec4899; }
        .model-name { font-weight: 600; color: var(--text-primary); flex: 1; }
        .model-tier { font-size: 0.7rem; color: var(--text-muted); }
    </style>
</head>
<body>
    <div class="header">
        <div class="header-left">
            <div class="logo">⚡</div>
            <h1><span>MCPlex</span></h1>
            <span class="version">v__MCPLEX_VERSION__</span>
        </div>
        <div class="header-right">
            <button class="auth-btn" id="api-key-btn" type="button" title="Configure dashboard API key">🔑 API Key</button>
            <span class="refresh-hint" id="last-update">—</span>
            <div class="status-pill" id="security-pill" title="Security posture">
                🛡️ <span id="security-status">…</span>
            </div>
            <div class="status-pill">
                <div class="status-dot"></div>
                Online · <span id="uptime">0s</span>
            </div>
        </div>
    </div>
    <div class="auth-banner" id="auth-banner">
        <span>🔒 Dashboard authentication required. Enter your <code>dashboard_api_key</code>:</span>
        <input class="auth-input" id="auth-key-input" type="password" placeholder="Bearer API key" autocomplete="off">
        <button class="auth-submit" id="auth-save-btn" type="button">Save Key</button>
        <button class="auth-btn" id="auth-clear-btn" type="button">Clear</button>
    </div>
    <div class="container">
        <div class="metrics-grid" id="metrics-grid"></div>
        <div class="grid-2">
            <div class="section">
                <div class="section-header">
                    🔧 Tool Performance
                    <span class="count" id="tool-count">0</span>
                </div>
                <table>
                    <thead>
                        <tr>
                            <th>Tool Name</th>
                            <th>Calls</th>
                            <th>Avg</th>
                            <th>P95</th>
                            <th>Status</th>
                        </tr>
                    </thead>
                    <tbody id="tool-stats"></tbody>
                </table>
            </div>
            <div class="section">
                <div class="section-header">
                    📡 Server Fleet
                    <span class="count" id="server-count">0</span>
                </div>
                <table>
                    <thead>
                        <tr>
                            <th>Server</th>
                            <th>Transport</th>
                            <th>Tools</th>
                            <th>Status</th>
                        </tr>
                    </thead>
                    <tbody id="server-list"></tbody>
                </table>
            </div>
        </div>
        <div class="section">
            <div class="section-header">
                📋 Live Event Stream
                <span class="count" id="event-count">0</span>
            </div>
            <div class="event-feed" id="event-feed"></div>
        </div>
        <div class="section">
            <div class="section-header">
                🤖 Compatible Models
                <span class="count">Frontier Models</span>
            </div>
            <div class="models-grid">
                <div class="model-row"><span class="model-provider mp-openai">OpenAI</span><span class="model-name">GPT-6.3 Astra</span><span class="model-tier">Flagship (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-openai">OpenAI</span><span class="model-name">GPT-6.2 Sol</span><span class="model-tier">Coding &amp; Systems (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-openai">OpenAI</span><span class="model-name">GPT-6.1 Terra</span><span class="model-tier">Balanced (1.05M)</span></div>
                <div class="model-row"><span class="model-provider mp-openai">OpenAI</span><span class="model-name">GPT-6 Luna</span><span class="model-tier">Fast Economy (1.05M)</span></div>
                <div class="model-row"><span class="model-provider mp-anthropic">Anthropic</span><span class="model-name">Claude Fable 5.2</span><span class="model-tier">Extended Horizon (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-anthropic">Anthropic</span><span class="model-name">Claude Mythos 5.2</span><span class="model-tier">Frontier Synthesis</span></div>
                <div class="model-row"><span class="model-provider mp-anthropic">Anthropic</span><span class="model-name">Claude Opus 5.5</span><span class="model-tier">Frontier Agentic (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-anthropic">Anthropic</span><span class="model-name">Claude Sonnet 5.5</span><span class="model-tier">High-Speed Code (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-anthropic">Anthropic</span><span class="model-name">Claude Haiku 5.5</span><span class="model-tier">Low-Latency (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-google">Google</span><span class="model-name">Gemini 4 Carbon</span><span class="model-tier">Frontier (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-google">Google</span><span class="model-name">Gemini 4 Neon</span><span class="model-tier">Multimodal Speed (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-google">Google</span><span class="model-name">Gemini 3.8 Flash</span><span class="model-tier">High-Throughput (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-deepseek">DeepSeek</span><span class="model-name">DeepSeek V4 Pro</span><span class="model-tier">Open Frontier (1M)</span></div>
                <div class="model-row"><span class="model-provider mp-xai">xAI</span><span class="model-name">Grok 4.7</span><span class="model-tier">Real-Time Reasoning (500K)</span></div>
                <div class="model-row"><span class="model-provider mp-meta">Meta</span><span class="model-name">Llama 4</span><span class="model-tier">Open Weights (1M Maverick / 10M Scout)</span></div>
            </div>
        </div>
    </div>
    <footer class="eco-footer">
        <span>MCPlex v__MCPLEX_VERSION__ · MCP 2025-11-25</span>
        <div class="eco-links">
            <a class="eco-link" href="https://github.com/ModernOps888/agentlens" target="_blank" rel="noopener">
                🔍 AgentLens
            </a>
            <a class="eco-link" href="https://github.com/ModernOps888/the-forge" target="_blank" rel="noopener">
                🔥 The Forge
            </a>
            <a class="eco-link" href="https://github.com/ModernOps888/mcplex" target="_blank" rel="noopener">
                ⭐ GitHub
            </a>
        </div>
    </footer>
    <script>
        let prevCounters = {};
        const API_KEY_STORAGE = 'mcplex_dashboard_api_key';

        function getStoredApiKey() {
            try { return localStorage.getItem(API_KEY_STORAGE) || ''; } catch (_) { return ''; }
        }

        function setStoredApiKey(key) {
            try {
                if (key) localStorage.setItem(API_KEY_STORAGE, key);
                else localStorage.removeItem(API_KEY_STORAGE);
            } catch (_) {}
        }

        function showAuthBanner(show) {
            const banner = document.getElementById('auth-banner');
            if (banner) banner.classList.toggle('visible', !!show);
        }

        async function dashFetch(url) {
            const headers = {};
            const key = getStoredApiKey();
            if (key) headers['Authorization'] = `Bearer ${key}`;
            const res = await fetch(url, { headers });
            if (res.status === 401) {
                showAuthBanner(true);
                throw new Error('Unauthorized (401)');
            }
            if (!res.ok) {
                throw new Error(`HTTP ${res.status}`);
            }
            showAuthBanner(false);
            return res.json();
        }

        document.getElementById('api-key-btn').addEventListener('click', () => {
            const banner = document.getElementById('auth-banner');
            banner.classList.toggle('visible');
            if (banner.classList.contains('visible')) {
                const inp = document.getElementById('auth-key-input');
                inp.value = getStoredApiKey();
                inp.focus();
            }
        });
        document.getElementById('auth-save-btn').addEventListener('click', () => {
            const val = document.getElementById('auth-key-input').value.trim();
            setStoredApiKey(val);
            showAuthBanner(false);
            fetchData();
            fetchSecurityPosture();
        });
        document.getElementById('auth-clear-btn').addEventListener('click', () => {
            setStoredApiKey('');
            document.getElementById('auth-key-input').value = '';
        });

        function escapeHtml(str) {
            return String(str ?? '')
                .replace(/&/g, '&amp;')
                .replace(/</g, '&lt;')
                .replace(/>/g, '&gt;')
                .replace(/"/g, '&quot;')
                .replace(/'/g, '&#39;');
        }

        async function fetchData() {
            try {
                const [metrics, servers] = await Promise.all([
                    dashFetch('/api/metrics'),
                    dashFetch('/api/servers'),
                ]);
                updateMetrics(metrics);
                updateToolStats(metrics.tools || []);
                updateServers(servers.servers || []);
                updateEvents(metrics.recent_events || []);
                document.getElementById('last-update').textContent = new Date().toLocaleTimeString();
            } catch (e) {
                console.error('Failed to fetch data:', e);
            }
        }

        function trendArrow(key, current) {
            const prev = prevCounters[key] || 0;
            if (current > prev && prev > 0) return ' ↑';
            return '';
        }

        function updateMetrics(data) {
            const c = data.counters || {};
            document.getElementById('uptime').textContent = c.uptime || '0s';

            const grid = document.getElementById('metrics-grid');
            grid.innerHTML = `
                <div class="metric-card">
                    <div class="icon">📥</div>
                    <div class="label">Total Requests</div>
                    <div class="value">${(c.total_requests || 0).toLocaleString()}${trendArrow('req', c.total_requests)}</div>
                    <div class="subtext">since startup</div>
                </div>
                <div class="metric-card accent">
                    <div class="icon">🔧</div>
                    <div class="label">Tool Calls</div>
                    <div class="value">${(c.total_tool_calls || 0).toLocaleString()}${trendArrow('tc', c.total_tool_calls)}</div>
                    <div class="subtext">dispatched to upstreams</div>
                </div>
                <div class="metric-card highlight">
                    <div class="icon">🎯</div>
                    <div class="label">Tokens Saved</div>
                    <div class="value">${formatNumber(c.total_tokens_saved || 0)}</div>
                    <div class="subtext">via intelligent routing</div>
                </div>
                <div class="metric-card">
                    <div class="icon">🧠</div>
                    <div class="label">Routing Queries</div>
                    <div class="value">${(c.total_routing_queries || 0).toLocaleString()}</div>
                    <div class="subtext">semantic matches</div>
                </div>
                <div class="metric-card ${(c.total_errors || 0) > 0 ? 'error' : ''}">
                    <div class="icon">${(c.total_errors || 0) > 0 ? '⚠️' : '✅'}</div>
                    <div class="label">Errors</div>
                    <div class="value">${(c.total_errors || 0).toLocaleString()}</div>
                    <div class="subtext">${(c.total_errors || 0) === 0 ? 'all clear' : 'check event log'}</div>
                </div>
                <div class="metric-card ${(c.blocked_tool_calls || 0) > 0 ? 'error' : ''}">
                    <div class="icon">🛡️</div>
                    <div class="label">Blocked Calls</div>
                    <div class="value">${(c.blocked_tool_calls || 0).toLocaleString()}</div>
                    <div class="subtext">RBAC and allowlist denies</div>
                </div>
                <div class="metric-card ${(c.rejected_tool_calls || 0) > 0 ? 'error' : ''}">
                    <div class="icon">🧪</div>
                    <div class="label">Rejected Inputs</div>
                    <div class="value">${(c.rejected_tool_calls || 0).toLocaleString()}</div>
                    <div class="subtext">invalid tool payloads stopped</div>
                </div>
            `;
            prevCounters = { req: c.total_requests, tc: c.total_tool_calls };
        }

        function updateToolStats(tools) {
            const tbody = document.getElementById('tool-stats');
            document.getElementById('tool-count').textContent = tools.length;
            if (!tools.length) {
                // Fixes #10 UX: When requests exist but no tool calls have been
                // recorded, show a helpful hint instead of the generic empty state.
                // This addresses the macOS scenario where clients stay in
                // meta-tool discovery loops without invoking mcplex_call_tool.
                const reqCount = prevCounters.req || 0;
                const hint = reqCount > 0
                    ? `No tool calls recorded yet — gateway has served ${reqCount} request${reqCount !== 1 ? 's' : ''}. Discovery/list traffic doesn't appear here.`
                    : 'No tool calls yet';
                tbody.innerHTML = `<tr><td colspan="5"><div class="empty-state"><div class="empty-icon">🔧</div>${hint}</div></td></tr>`;
                return;
            }
            tbody.innerHTML = tools.map(t => {
                const errRate = t.invocations > 0 ? (t.errors / t.invocations * 100) : 0;
                const statusBadge = t.errors > 0
                    ? `<span class="badge badge-error"><span class="badge-dot"></span>${Number(t.errors) || 0} err</span>`
                    : `<span class="badge badge-success"><span class="badge-dot"></span>OK</span>`;
                return `
                    <tr>
                        <td><strong>${escapeHtml(t.name)}</strong></td>
                        <td class="mono">${Number(t.invocations) || 0}</td>
                        <td class="mono">${escapeHtml(t.avg_ms)}ms</td>
                        <td class="mono">${Number(t.p95_ms) || 0}ms</td>
                        <td>${statusBadge}</td>
                    </tr>
                `;
            }).join('');
        }

        function updateServers(servers) {
            const tbody = document.getElementById('server-list');
            const connected = servers.filter(s => s.connected).length;
            document.getElementById('server-count').textContent = `${connected}/${servers.length}`;
            if (!servers.length) {
                tbody.innerHTML = '<tr><td colspan="4"><div class="empty-state"><div class="empty-icon">📡</div>No servers configured</div></td></tr>';
                return;
            }
            tbody.innerHTML = servers.map(s => `
                <tr>
                    <td><strong>${escapeHtml(s.name)}</strong></td>
                    <td><span class="badge badge-info">${escapeHtml(s.transport)}</span></td>
                    <td class="mono">${Number(s.tools) || 0}</td>
                    <td>${s.connected
                        ? '<span class="badge badge-success"><span class="badge-dot"></span>Connected</span>'
                        : '<span class="badge badge-error"><span class="badge-dot"></span>Down</span>'}</td>
                </tr>
            `).join('');
        }

        function updateEvents(events) {
            const feed = document.getElementById('event-feed');
            document.getElementById('event-count').textContent = events.length;
            if (!events.length) {
                feed.innerHTML = '<div class="empty-state"><div class="empty-icon">📋</div>Waiting for events…</div>';
                return;
            }
            const typeConfig = {
                tool_call:     { color: 'var(--accent)',         icon: '🔧' },
                routing:       { color: 'var(--success)',        icon: '🧠' },
                request:       { color: 'var(--text-secondary)', icon: '📥' },
                security:      { color: 'var(--error)',          icon: '🛡️' },
                tool_blocked:  { color: 'var(--error)',          icon: '🚫' },
                server_disconnect: { color: 'var(--warning)',    icon: '⚠️' },
                server_reconnect:  { color: 'var(--success)',    icon: '🔄' },
            };
            feed.innerHTML = events.slice(0, 50).map(e => {
                const time = new Date(e.timestamp).toLocaleTimeString();
                const cfg = typeConfig[e.event_type] || { color: 'var(--text-primary)', icon: '•' };
                const latency = e.duration_ms ? `<span class="latency">${Number(e.duration_ms) || 0}ms</span>` : '';
                const saved = e.tokens_saved ? `<span class="save-tag">🎯 ${Number(e.tokens_saved) || 0} saved</span>` : '';
                const detailText = e.tool_name || (e.details && (e.details.query || e.details.detail)) || e.server_name || '';
                return `
                    <div class="event-item">
                        <div class="event-time">${escapeHtml(time)}</div>
                        <div class="event-type" style="color:${cfg.color}">${cfg.icon} ${escapeHtml(e.event_type)}</div>
                        <div class="event-detail">${escapeHtml(detailText)} ${latency} ${saved}</div>
                    </div>
                `;
            }).join('');
        }

        function formatNumber(n) {
            if (n >= 1000000) return (n / 1000000).toFixed(1) + 'M';
            if (n >= 1000) return (n / 1000).toFixed(1) + 'K';
            return n.toString();
        }

        async function fetchSecurityPosture() {
            try {
                const cfg = await dashFetch('/api/config');
                const sec = cfg.security || {};
                const parts = [];
                parts.push(sec.rbac_enabled ? 'RBAC ✓' : 'RBAC ✗');
                parts.push(sec.audit_enabled ? 'Audit ✓' : 'Audit ✗');
                document.getElementById('security-status').textContent = parts.join(' · ');
            } catch (e) {
                document.getElementById('security-status').textContent = 'unknown';
            }
        }

        fetchData();
        fetchSecurityPosture();
        setInterval(fetchData, 3000);
    </script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    fn build_dashboard_test_state(dashboard_api_key: Option<&str>) -> Arc<AppState> {
        let mut config: crate::config::AppConfig =
            toml::from_str("[gateway]\n").expect("minimal config");
        config.gateway.dashboard_api_key = dashboard_api_key.map(|k| k.to_string());

        let security = crate::security::SecurityEngine::new(&config);
        let router = crate::router::create_router(&config);
        let cache = crate::protocol::cache::ToolCache::new(
            config.cache.ttl_seconds,
            config.cache.max_entries,
            config.cache.patterns.clone(),
        );
        let multiplexer = crate::protocol::multiplexer::Multiplexer::from_tools_for_test(vec![]);
        let initial_gateway_auth = config.is_gateway_auth_configured();
        let initial_dashboard_auth = config.is_dashboard_auth_configured();

        Arc::new(AppState {
            config: tokio::sync::RwLock::new(config),
            metrics: crate::observe::metrics::MetricsCollector::new(),
            multiplexer: tokio::sync::RwLock::new(multiplexer),
            security: tokio::sync::RwLock::new(security),
            router: tokio::sync::RwLock::new(router),
            cache,
            rate_limiter: Arc::new(crate::protocol::transport::RateLimiter::new(0)),
            agentlens: None,
            auth_ever_enabled: std::sync::atomic::AtomicBool::new(initial_gateway_auth),
            dashboard_auth_ever_enabled: std::sync::atomic::AtomicBool::new(initial_dashboard_auth),
        })
    }

    #[tokio::test]
    async fn dashboard_html_links_svg_and_ico_favicons() {
        let state = build_dashboard_test_state(None);
        let app = DashboardServer::build_router(state, vec![], Some("127.0.0.1:9090".to_string()));

        let resp = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .expect("GET /");
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("read html");
        let html = std::str::from_utf8(&body).expect("utf-8 html");

        assert!(html.contains(r#"<link rel="icon" href="/favicon.ico" sizes="32x32">"#));
        assert!(html.contains(r#"<link rel="icon" href="/favicon.svg" type="image/svg+xml">"#));
        assert!(html.contains(env!("CARGO_PKG_VERSION")));
    }

    #[tokio::test]
    async fn favicon_svg_and_ico_serve_valid_brand_assets_with_headers() {
        let state = build_dashboard_test_state(None);
        let app = DashboardServer::build_router(state, vec![], Some("127.0.0.1:9090".to_string()));

        let svg_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/favicon.svg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("GET /favicon.svg");
        assert_eq!(svg_resp.status(), StatusCode::OK);
        assert_eq!(
            svg_resp
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/svg+xml; charset=utf-8")
        );
        assert_eq!(
            svg_resp
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=86400")
        );
        assert_eq!(
            svg_resp
                .headers()
                .get(axum::http::header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let svg_bytes = axum::body::to_bytes(svg_resp.into_body(), usize::MAX)
            .await
            .expect("read svg");
        let svg_text = std::str::from_utf8(&svg_bytes).expect("utf-8 svg");
        assert_eq!(svg_text, FAVICON_SVG);
        assert!(svg_text.starts_with("<svg"));
        assert!(svg_text.contains("#06b6d4"));
        assert!(svg_text.contains("#8b5cf6"));
        assert!(svg_text.contains("#ec4899"));

        let ico_resp = app
            .oneshot(
                Request::builder()
                    .uri("/favicon.ico")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("GET /favicon.ico");
        assert_eq!(ico_resp.status(), StatusCode::OK);
        assert_eq!(
            ico_resp
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/x-icon")
        );
        assert_eq!(
            ico_resp
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=86400")
        );
        assert_eq!(
            ico_resp
                .headers()
                .get(axum::http::header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let ico_bytes = axum::body::to_bytes(ico_resp.into_body(), usize::MAX)
            .await
            .expect("read ico");
        assert_eq!(ico_bytes.as_ref(), FAVICON_ICO);
        // Valid ICONDIR header: reserved=0, type=1 (ICO), count=3 (16x16, 32x32, 48x48)
        assert!(ico_bytes.len() > 64);
        assert_eq!(&ico_bytes[..6], &[0x00, 0x00, 0x01, 0x00, 0x03, 0x00]);
    }

    #[tokio::test]
    async fn favicons_load_without_auth_while_api_stays_protected() {
        let state = build_dashboard_test_state(Some("dash-secret-key"));
        let app = DashboardServer::build_router(state, vec![], Some("127.0.0.1:9090".to_string()));

        for public_path in ["/", "/favicon.svg", "/favicon.ico"] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(public_path)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .expect("public asset request");
            assert_eq!(
                resp.status(),
                StatusCode::OK,
                "public asset {} must remain reachable without Bearer header",
                public_path
            );
        }

        for protected_path in [
            "/api/metrics",
            "/api/config",
            "/favicon.svg/extra",
            "/favicon",
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(protected_path)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .expect("protected request");
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "non-exempt path {} must fail closed with 401",
                protected_path
            );
        }

        let authed_api = app
            .oneshot(
                Request::builder()
                    .uri("/api/metrics")
                    .header(axum::http::header::AUTHORIZATION, "Bearer dash-secret-key")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("authed /api/metrics");
        assert_eq!(authed_api.status(), StatusCode::OK);
    }
}
