//! Thin binary entrypoint for the open-source `owlspace-server`.

use std::process::ExitCode;

use clap::{Parser, error::ErrorKind};
use owlspace_server::{
    BuiltServer, ServerBuilder, ServerConfig,
    config::{AdminCommand, ConfigArgs, ServerCommand},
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
    if args.migrate_only {
        if args.command.is_some() {
            eprintln!("--migrate-only cannot be used with an operator subcommand");
            return ExitCode::from(2);
        }
        let result = match ServerConfig::load_migration_database_url(&args) {
            Ok(direct) => migrations::apply(&direct).await,
            Err(error) => Err(error.into()),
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

    let config = match ServerConfig::load(&args) {
        Ok(config) => config,
        Err(error) => {
            error!(%error, "invalid server configuration");
            return ExitCode::FAILURE;
        }
    };

    if let Some(ServerCommand::Admin {
        command: AdminCommand::GrantOwner(input),
    }) = args.command
    {
        return match ServerBuilder::single_organization(config)
            .grant_owner(input.into_selector())
            .await
        {
            Ok(account_id) => {
                println!("Granted Organization owner to {account_id}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                error!(%error, "could not grant Organization owner");
                ExitCode::FAILURE
            }
        };
    }

    let (mode, scheduler, bind) = (config.mode, config.scheduler, config.bind);
    let app = match ServerBuilder::single_organization(config)
        .build_server()
        .await
    {
        Ok(app) => app,
        Err(error) => {
            error!(%error, "server startup failed");
            return ExitCode::FAILURE;
        }
    };

    if app.private_router.is_some() && app.private_bind.is_none() {
        error!("OWLSPACE_GATEWAY_INTERNAL_BIND is required for private Gateway callbacks");
        return ExitCode::FAILURE;
    }

    let listener = match TcpListener::bind(bind).await {
        Ok(listener) => listener,
        Err(err) => {
            error!(%bind, error = %err, "failed to bind TCP listener");
            return ExitCode::FAILURE;
        }
    };

    let bind = listener.local_addr().unwrap_or(bind);
    info!(
        mode = mode.as_str(),
        scheduler = ?scheduler,
        %bind,
        "owlspace-server listening"
    );

    serve(listener, app).await
}

async fn serve(listener: TcpListener, app: BuiltServer) -> ExitCode {
    let private = match (app.private_bind, app.private_router) {
        (Some(address), Some(router)) => match TcpListener::bind(address).await {
            Ok(listener) => {
                let bind = listener.local_addr().unwrap_or(address);
                info!(%bind, "owlspace-server private listener");
                Some((listener, router))
            }
            Err(error) => {
                error!(%address, %error, "failed to bind private listener");
                return ExitCode::FAILURE;
            }
        },
        (Some(_), None) => {
            error!("private Gateway bind requires Gateway mode and a shared secret");
            return ExitCode::FAILURE;
        }
        (None, _) => None,
    };
    let (shutdown, scheduler_shutdown) = tokio::sync::watch::channel(());
    let mut private_shutdown = shutdown.subscribe();
    let private_serve = async move {
        if let Some((listener, router)) = private {
            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = private_shutdown.changed().await;
                })
                .await?;
        }
        Ok::<_, std::io::Error>(())
    };
    let signal_shutdown = shutdown.clone();
    let drain = app
        .drain_worker
        .map(|worker| worker.spawn(shutdown.subscribe()));
    let scheduler = app
        .scheduler
        .map(|scheduler| scheduler.spawn(scheduler_shutdown));
    let public_serve = axum::serve(
        listener,
        app.router
            .into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        let _ = signal_shutdown.send(());
    });
    let serve = tokio::try_join!(async { public_serve.await }, private_serve);
    drop(shutdown);
    let scheduler_result = match scheduler {
        Some(task) => task.await,
        None => Ok(()),
    };
    let drain_result = match drain {
        Some(task) => task.await,
        None => Ok(()),
    };
    if let Err(err) = serve {
        error!(error = %err, "server exited with error");
        return ExitCode::FAILURE;
    }

    if let Err(err) = scheduler_result.and(drain_result) {
        error!(error = %err, "Core scheduler task failed");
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
