//! Entrypoint for the cozy Aurahub Rust backend.

mod bouncer;
mod courier;
mod doors;
mod forager;
mod heart;
mod lantern;
mod owls;
mod pantry;
mod stream_buddy;
mod switches;
mod tmdb;
mod vault;
mod velvet_rope;

use std::net::SocketAddr;

use axum::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, ORIGIN};
use axum::http::{HeaderValue, Method};
use tower_http::compression::CompressionLayer;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing::{error, info};

use crate::heart::AppState;
use crate::pantry::Config;

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=info".into()),
        )
        .init();

    let cfg = Config::from_env();
    if cfg.jwt_secret.is_empty() {
        error!("JWT_SECRET must be set before starting the API");
        std::process::exit(1);
    }

    let pool = match vault::connect_postgres(&cfg.database_url).await {
        Ok(p) => p,
        Err(err) => {
            error!("Could not connect to database: {err}");
            std::process::exit(1);
        }
    };
    if let Err(err) = vault::ensure_schema(&pool).await {
        error!("Failed to ensure database schema: {err}");
        std::process::exit(1);
    }

    let redis_client = match redis::Client::open(cfg.valkey_url.as_str()) {
        Ok(c) => c,
        Err(err) => {
            error!("Invalid Valkey URL: {err}");
            std::process::exit(1);
        }
    };
    let mut cache = match redis::aio::ConnectionManager::new(redis_client).await {
        Ok(m) => m,
        Err(err) => {
            error!("Could not connect to Valkey: {err}");
            std::process::exit(1);
        }
    };
    if let Err(err) = redis::cmd("PING").query_async::<String>(&mut cache).await {
        error!("Valkey ping failed: {err}");
        std::process::exit(1);
    }

    let opensearch = lantern::Lantern::from_config(
        &cfg.opensearch_url,
        &cfg.opensearch_user,
        &cfg.opensearch_password,
        cfg.opensearch_insecure,
    );
    if let Some(os) = &opensearch {
        let os_bg = os.clone();
        tokio::spawn(async move {
            if let Err(err) = os_bg.ensure_index().await {
                tracing::warn!("[OpenSearch] Index check warning: {err}");
            }
        });
    }

    let origins: Vec<HeaderValue> = cfg
        .allowed_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([ORIGIN, CONTENT_TYPE, ACCEPT, AUTHORIZATION]);

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let courier = courier::Courier::from_config(&cfg).await;
    let courier_shutdown = courier.clone();
    let port = cfg.port;
    let state = AppState::new(pool, cache, opensearch, courier, cfg);
    let mut worker_handles = owls::spawn_all(state.clone(), shutdown_rx.clone());
    if let Some(h) = forager::spawn(state.clone(), shutdown_rx) {
        worker_handles.push(h);
    }
    let app = doors::build_router(state)
        .layer(cors)
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http());

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(err) => {
            error!("Failed to bind {addr}: {err}");
            std::process::exit(1);
        }
    };

    info!("Aurahub Rust backend listening on http://{addr}");
    if let Err(err) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    {
        error!("Server error: {err}");
    }
    let _ = shutdown_tx.send(true);
    for handle in worker_handles {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), handle).await;
    }
    if let Some(c) = courier_shutdown {
        c.close().await;
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    info!("Shutdown signal received, exiting gracefully...");
}
