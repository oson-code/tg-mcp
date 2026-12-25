//! Serving the MCP server over stdio and Streamable HTTP.
//!
//! - stdio: newline-delimited JSON-RPC on stdin/stdout. Nothing else may
//!   write to stdout; logs go to stderr.
//! - HTTP: stateless Streamable HTTP on `/mcp`: no `Mcp-Session-Id`, every
//!   POST is served on its own, and responses use SSE framing. The request
//!   checks in [`crate::http_security`] (Origin, protocol negotiation, bearer
//!   token, Host) run in front of rmcp, whose own Host and Origin checks are
//!   turned off so that every rejection comes from one place with one
//!   wording.

use std::net::SocketAddr;
use std::sync::Arc;

use rmcp::ServiceExt as _;
use rmcp::service::ServerInitializeError;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio_util::sync::CancellationToken;

use crate::http_security::{self, GuardConfig, HttpToken, NegotiationConfig};
use crate::oauth::{self, Oauth, OauthSettings};
use crate::server::TelegramMcpServer;
use crate::settings::{Settings, Transport};

/// Errors from running a transport.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// The MCP session failed during initialization.
    #[error("MCP initialization failed: {0}")]
    Initialize(Box<ServerInitializeError>),
    /// The background service task failed.
    #[error("MCP service task failed: {0}")]
    Join(#[from] tokio::task::JoinError),
    /// Binding or serving the HTTP listener failed.
    #[error("HTTP server error: {0}")]
    Io(#[from] std::io::Error),
    /// The selected transport is not available in this build.
    #[error("{0}")]
    Unsupported(String),
}

/// HTTP transport options.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpOptions {
    /// Accepted `Host` values: exact, or `host:*` for any port.
    pub allowed_hosts: Vec<String>,
    /// Accepted `Origin` values: exact, or `scheme://host:*` for any port.
    /// Empty rejects every request that carries an `Origin` header.
    pub allowed_origins: Vec<String>,
    /// The fixed bearer token accepted on `/mcp`, if any.
    pub http_token: Option<HttpToken>,
    /// The passcode sign-in for apps, if it is set up; its tokens open `/mcp` as well.
    pub oauth: Option<OauthSettings>,
}

impl HttpOptions {
    /// Options taken from [`Settings`].
    #[must_use]
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            allowed_hosts: settings.allowed_hosts.clone(),
            allowed_origins: settings.allowed_origins.clone(),
            http_token: settings.http_token.clone(),
            oauth: settings.oauth.clone(),
        }
    }
}

/// Serves one MCP session over stdin/stdout until the client disconnects or
/// `shutdown` is cancelled.
///
/// # Errors
///
/// Returns an error if initialization fails for a reason other than the
/// client closing the connection or shutdown being requested.
pub async fn serve_stdio<S: Send + Sync + 'static>(
    server: TelegramMcpServer<S>,
    shutdown: CancellationToken,
) -> Result<(), TransportError> {
    serve_io(server, rmcp::transport::stdio(), shutdown).await
}

/// Serves one MCP session over any byte stream pair, e.g. a
/// `tokio::io::duplex` in tests.
///
/// # Errors
///
/// As [`serve_stdio`].
pub async fn serve_io<S, R, W>(
    server: TelegramMcpServer<S>,
    io: (R, W),
    shutdown: CancellationToken,
) -> Result<(), TransportError>
where
    S: Send + Sync + 'static,
    R: tokio::io::AsyncRead + Send + Unpin + 'static,
    W: tokio::io::AsyncWrite + Send + Unpin + 'static,
{
    let running = match server.serve_with_ct(io, shutdown.child_token()).await {
        Ok(running) => running,
        Err(ServerInitializeError::ConnectionClosed(reason)) => {
            tracing::info!(%reason, "client disconnected before initializing");
            return Ok(());
        }
        Err(ServerInitializeError::Cancelled) => return Ok(()),
        Err(e) => return Err(TransportError::Initialize(Box::new(e))),
    };
    let reason = running.waiting().await?;
    tracing::info!(?reason, "MCP session ended");
    Ok(())
}

/// Builds the axum router for the Streamable HTTP transport.
///
/// # Errors
///
/// As [`http_router_with_routes`].
pub fn http_router<S: Send + Sync + 'static>(
    server: TelegramMcpServer<S>,
    options: &HttpOptions,
    shutdown: &CancellationToken,
) -> Result<axum::Router, TransportError> {
    http_router_with_routes(server, options, axum::Router::new(), shutdown)
}

/// [`http_router`] with extra routes (for example the signed media download
/// and upload routes) next to `/mcp`. The extra routes get the Origin check
/// but neither bearer authentication nor the Host check. The routes of the passcode sign-in are
/// added when it is set up.
///
/// # Errors
///
/// Returns [`TransportError::Unsupported`] when the sign-in cannot be set up.
pub fn http_router_with_routes<S: Send + Sync + 'static>(
    server: TelegramMcpServer<S>,
    options: &HttpOptions,
    extra_routes: axum::Router,
    shutdown: &CancellationToken,
) -> Result<axum::Router, TransportError> {
    let oauth = options
        .oauth
        .clone()
        .map(|s| Oauth::open(s).map(Arc::new))
        .transpose()
        .map_err(TransportError::Unsupported)?;
    let server_version = server.version().to_owned();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(false)
        .with_cancellation_token(shutdown.child_token())
        .disable_allowed_hosts()
        .disable_allowed_origins();
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let guard = Arc::new(GuardConfig {
        token: options.http_token.clone(),
        oauth: oauth.clone(),
        allowed_hosts: options.allowed_hosts.clone(),
    });
    let negotiation = Arc::new(NegotiationConfig {
        allowed_origins: options.allowed_origins.clone(),
        authenticated: options.http_token.is_some() || oauth.is_some(),
        server_version,
    });
    let mcp = axum::Router::new().route_service("/mcp", service).layer(
        axum::middleware::from_fn_with_state(guard, http_security::guard_mcp),
    );
    let sign_in = oauth.map_or_default(oauth::routes);
    Ok(mcp
        .merge(sign_in)
        .merge(extra_routes)
        .layer(axum::middleware::from_fn_with_state(
            negotiation,
            http_security::negotiate,
        )))
}

/// Serves Streamable HTTP on `host:port` until `shutdown` is cancelled.
///
/// # Errors
///
/// Returns an error if the listener cannot be bound or the server fails.
pub async fn serve_http<S: Send + Sync + 'static>(
    server: TelegramMcpServer<S>,
    host: &str,
    port: u16,
    options: &HttpOptions,
    shutdown: CancellationToken,
) -> Result<(), TransportError> {
    serve_http_with_routes(server, host, port, options, axum::Router::new(), shutdown).await
}

/// [`serve_http`] with extra routes (for example the signed media download and upload
/// routes) served next to `/mcp`.
///
/// # Errors
///
/// As [`serve_http`].
pub async fn serve_http_with_routes<S: Send + Sync + 'static>(
    server: TelegramMcpServer<S>,
    host: &str,
    port: u16,
    options: &HttpOptions,
    extra_routes: axum::Router,
    shutdown: CancellationToken,
) -> Result<(), TransportError> {
    let router = http_router_with_routes(server, options, extra_routes, &shutdown)?;
    let listener = tokio::net::TcpListener::bind((host, port)).await?;
    tracing::info!(address = %listener.local_addr()?, "serving Streamable HTTP on /mcp");
    // The sign-in counts wrong passcodes per client address.
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service)
        .with_graceful_shutdown(async move { shutdown.cancelled_owned().await })
        .await?;
    Ok(())
}

/// Serves the transport selected in `settings`.
///
/// # Errors
///
/// Returns [`TransportError::Unsupported`] for the legacy SSE transport,
/// which is not available yet, and transport errors otherwise.
pub async fn serve<S: Send + Sync + 'static>(
    server: TelegramMcpServer<S>,
    settings: &Settings,
    shutdown: CancellationToken,
) -> Result<(), TransportError> {
    serve_with_routes(server, settings, axum::Router::new(), shutdown).await
}

/// [`serve`] with extra routes for the HTTP transport, merged next to `/mcp`; ignored for
/// stdio.
///
/// # Errors
///
/// As [`serve`].
pub async fn serve_with_routes<S: Send + Sync + 'static>(
    server: TelegramMcpServer<S>,
    settings: &Settings,
    extra_routes: axum::Router,
    shutdown: CancellationToken,
) -> Result<(), TransportError> {
    match settings.transport {
        Transport::Stdio => {
            tracing::info!("Running MCP server (stdio)...");
            serve_stdio(server, shutdown).await
        }
        Transport::Http => {
            crate::settings::check_http_exposure(&settings.host, settings.is_authenticated())
                .map_err(TransportError::Unsupported)?;
            tracing::info!(
                "Running MCP server (http) on {}:{}...",
                settings.host,
                settings.port
            );
            let options = HttpOptions::from_settings(settings);
            serve_http_with_routes(
                server,
                &settings.host,
                settings.port,
                &options,
                extra_routes,
                shutdown,
            )
            .await
        }
        Transport::Sse => Err(TransportError::Unsupported(
            "MCP_TRANSPORT 'sse' (legacy HTTP+SSE) is not supported by this build yet; \
             use stdio or http."
                .to_owned(),
        )),
    }
}
