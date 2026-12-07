//! Thin binary entrypoint for the open-source `owlspace-server`.

use std::process::ExitCode;

use clap::{Parser, error::ErrorKind};
use owlspace_server::{
    ServerBuilder, ServerConfig,
    config::{ConfigArgs, ConfigError},
    migrations,
};
use tokio::net::TcpListener;
use tracing::{error, info};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = match ConfigArgs::try_parse() {
        Ok(args) => args,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) =>
        {
            error.exit()
        }
        Err(_) => {
            eprintln!("invalid command-line arguments; see owlspace-server --help");
            return ExitCode::from(2);
        }
    };
    let config = match ServerConfig::load(&args) {
        Ok(config) => config,
        Err(error) => {
            error!(%error, "invalid server configuration");
            return ExitCode::FAILURE;
        }
    };

    if args.migrate_only {
        let result = if let Some(direct) = &config.migration_database_url {
            migrations::apply(direct).await
        } else {
            Err(ConfigError::Missing("OWLSPACE_MIGRATION_DATABASE_URL").into())
        };
        return match result {
            Ok(()) => {
                info!("Core migrations applied");
                ExitCode::SUCCESS
            }
            Err(error) => {
                error!(%error, "migration failed");
                ExitCode::FAILURE
            }
        };
    }

    let (mode, scheduler, bind) = (config.mode, config.scheduler, config.bind);
    let app = match ServerBuilder::single_organization(config).build().await {
        Ok(app) => app,
        Err(error) => {
            error!(%error, "server startup failed");
            return ExitCode::FAILURE;
        }
    };

    let listener = match TcpListener::bind(bind).await {
        Ok(listener) => listener,
        Err(err) => {
            error!(%bind, error = %err, "failed to bind TCP listener");
            return ExitCode::FAILURE;
        }
    };

    info!(
        mode = mode.as_str(),
        scheduler = ?scheduler,
        %bind,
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
