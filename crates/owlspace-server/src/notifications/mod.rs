//! Device subscriptions and durable outbound notification delivery.

pub(crate) mod push;
pub(crate) mod runner;
pub(crate) mod vapid;
pub(crate) mod webhooks;

#[cfg(test)]
mod interop;

use std::sync::Arc;

use sqlx::PgPool;

use crate::{
    auth::AuthError,
    config::{ConfigError, ServerConfig},
    migrations::MigrationError,
    outbound::OutboundHttpClient,
};

pub(crate) struct Runners {
    pub(crate) vapid_public_key: Option<String>,
    pub(crate) push: Option<runner::PushRunner>,
    pub(crate) webhook: Option<runner::WebhookRunner>,
}

impl Runners {
    pub(crate) fn configure(
        config: &ServerConfig,
        #[cfg(test)] test_client: Option<OutboundHttpClient>,
        #[cfg(test)] test_clock: Option<Arc<std::sync::atomic::AtomicI64>>,
    ) -> Result<Self, ConfigError> {
        let webhook_key = config
            .outbound_webhook_key()?
            .map(|key| {
                webhooks::EncryptionKey::new(key)
                    .map(Arc::new)
                    .map_err(|_| ConfigError::InvalidEnv("OWLSPACE_WEBHOOK_ENCRYPTION_KEY"))
            })
            .transpose()?;
        let vapid = config.vapid()?;
        let vapid_public_key = vapid.as_ref().map(|vapid| vapid.public_key().to_owned());
        #[cfg(not(test))]
        let test_client = None;
        let client = if vapid.is_some() || webhook_key.is_some() {
            Some(
                test_client
                    .map_or_else(OutboundHttpClient::new, Ok)
                    .map_err(|_| ConfigError::Auth("cannot build outbound HTTPS client"))?,
            )
        } else {
            None
        };
        let webhook = webhook_key
            .zip(client.clone())
            .map(|(key, client)| runner::WebhookRunner {
                key,
                client,
                #[cfg(test)]
                test_clock,
            });
        let push = vapid
            .zip(client)
            .map(|(vapid, client)| runner::PushRunner::new(vapid, client, &config.pwa_base_path));
        Ok(Self {
            vapid_public_key,
            push,
            webhook,
        })
    }
}

pub(crate) async fn verify_webhook_setup(
    pool: &PgPool,
    key: Option<&webhooks::EncryptionKey>,
) -> Result<(), MigrationError> {
    let Some(sample) = webhooks::encryption_sample(pool)
        .await
        .map_err(AuthError::from)?
    else {
        return Ok(());
    };
    let key = key.ok_or(ConfigError::Auth("stored outbound webhooks require OWLSPACE_WEBHOOK_ENCRYPTION_KEY or OWLSPACE_WEBHOOK_ENCRYPTION_KEY_FILE"))?;
    sample.verify(key).map_err(|_| {
        ConfigError::Auth("OWLSPACE_WEBHOOK_ENCRYPTION_KEY cannot decrypt stored outbound webhooks")
            .into()
    })
}
