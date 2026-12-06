//! `owlspace` command-line interface.

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use owlspace_client::OwlSpaceClient;

#[derive(Debug, Parser)]
#[command(name = "owlspace", version, about = "OwlSpace CLI and Machine daemon")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Check the health of an OwlSpace deployment.
    Health {
        /// Deployment origin URL (for example `https://owlspace.app`).
        #[arg(long, default_value = "http://127.0.0.1:8080")]
        url: String,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Health { url } => match OwlSpaceClient::new(&url) {
            Ok(client) => match client.health().await {
                Ok(health) => match serde_json::to_string_pretty(&health) {
                    Ok(rendered) => {
                        println!("{rendered}");
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!("failed to encode response: {error}");
                        ExitCode::FAILURE
                    }
                },
                Err(error) => {
                    eprintln!("health check failed: {error}");
                    ExitCode::FAILURE
                }
            },
            Err(error) => {
                eprintln!("invalid deployment URL: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Command};

    #[test]
    fn parses_health_subcommand() {
        let cli = Cli::try_parse_from(["owlspace", "health", "--url", "https://space.example"])
            .expect("parse health");
        let Command::Health { url } = cli.command;
        assert_eq!(url, "https://space.example");
    }
}
