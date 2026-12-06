//! Thin binary entrypoint for the open-source `owlspace-server`.

use std::net::SocketAddr;
use std::process::ExitCode;

use clap::Parser;
use owlspace_server::{AppState, SchedulerMode, ServerMode, build_router};
use owlspace_types::TenancyMode;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tracing::{error, info};

#[derive(Debug, Parser)]
#[command(name = "owlspace-server", version, about = "OwlSpace server binary")]
struct Args {
    /// Server adapter mode.
    #[arg(long, env = "OWLSPACE_MODE", default_value = "all")]
    mode: ServerMode,

    /// Scheduler timer ownership mode.
    #[arg(long, env = "OWLSPACE_SCHEDULER", default_value = "internal")]
    scheduler: SchedulerMode,

    /// Socket address to bind.
    #[arg(long, env = "OWLSPACE_BIND", default_value = "127.0.0.1:8080")]
    bind: SocketAddr,

    /// Optional PostgreSQL connection URL.
    #[arg(long, env = "DATABASE_URL")]
    database_url: Option<String>,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let pool = match (args.mode, args.database_url.as_deref()) {
        (ServerMode::Gateway, _) | (_, None) => None,
        (_, Some(url)) => match PgPoolOptions::new().max_connections(5).connect(url).await {
            Ok(pool) => Some(pool),
            Err(err) => {
                error!(error = %err, "failed to connect to PostgreSQL");
                return ExitCode::FAILURE;
            }
        },
    };

    // The open-source binary always runs in fixed single-organization mode (spec/02).
    let state = AppState::new(
        args.mode,
        TenancyMode::SingleOrganization,
        true,
        false,
        pool,
    );
    let app = build_router(state);

    let listener = match TcpListener::bind(args.bind).await {
        Ok(listener) => listener,
        Err(err) => {
            error!(bind = %args.bind, error = %err, "failed to bind TCP listener");
            return ExitCode::FAILURE;
        }
    };

    info!(
        mode = args.mode.as_str(),
        scheduler = ?args.scheduler,
        bind = %args.bind,
        "owlspace-server listening"
    );

    if let Err(err) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
    {
        error!(error = %err, "server exited with error");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            error!(error = %err, "failed to install Ctrl+C signal handler");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                error!(error = %err, "failed to install SIGTERM signal handler");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    info!("received shutdown signal, draining in-flight requests");
}
