//! Provider-specific credential isolation and usage evidence for ACP launches.

use std::{io, path::PathBuf};

use owlspace_types::runtime_accounts::RuntimeAccountProvider;
use tokio::process::Command;

use crate::state::NativeAccount;

use super::{grok, invalid, kimi, minimax, opencode, qwen};

pub(in crate::daemon::runtime) enum UsageEvidence {
    Kimi(PathBuf),
    MiniMax(PathBuf),
    Grok(tempfile::TempDir),
    OpenCode(PathBuf),
    Qwen(Option<PathBuf>),
    Trae(PathBuf),
}

pub(in crate::daemon::runtime) fn prepare(
    provider: Option<RuntimeAccountProvider>,
    command: &mut Command,
    account: Option<&NativeAccount>,
    program: impl FnOnce() -> Option<PathBuf>,
) -> io::Result<Option<UsageEvidence>> {
    use RuntimeAccountProvider::{GrokBuild, KimiCode, MiniMaxCode, OpenCode, QwenCode, Trae};

    if account.is_some_and(|account| Some(account.provider) != provider) {
        return Err(invalid());
    }
    let evidence = match (provider, account) {
        (Some(KimiCode), Some(account)) => {
            kimi::isolate(command, &account.home);
            program().map(UsageEvidence::Kimi)
        }
        (Some(GrokBuild), Some(account)) => {
            grok::isolate(command, &account.home);
            Some(UsageEvidence::Grok(grok::isolated_socket(command)?))
        }
        (Some(MiniMaxCode), Some(account)) => {
            let (region, _) = minimax::region(&account.fingerprint)?;
            minimax::acp(command, &account.home, region);
            program().map(UsageEvidence::MiniMax)
        }
        (Some(OpenCode), account) => {
            if let Some(account) = account {
                opencode::isolate(command, &account.home);
            }
            program().map(UsageEvidence::OpenCode)
        }
        (Some(QwenCode), account) => {
            if let Some(account) = account {
                qwen::isolate(command, &account.home);
            }
            Some(UsageEvidence::Qwen(account.and_then(|_| program())))
        }
        (Some(Trae), None) => program().map(UsageEvidence::Trae),
        (_, Some(_)) => return Err(invalid()),
        (_, None) => None,
    };
    Ok(evidence)
}
