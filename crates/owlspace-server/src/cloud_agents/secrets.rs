use owlspace_types::cloud_agents::CloudProviderKind;
use ring::{
    aead, hmac,
    rand::{SecureRandom, SystemRandom},
};
use url::Url;
use uuid::Uuid;

use crate::auth::{AuthError, Result};

pub(crate) const KEY_VERSION: i16 = 1;

#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    ApiKey,
    Webhook,
}

pub(crate) struct SecretScope<'a> {
    pub org: Uuid,
    pub machine: Uuid,
    pub kind: CloudProviderKind,
    pub base_url: &'a str,
    pub key_version: i16,
}

impl SecretScope<'_> {
    fn aad(&self, purpose: Purpose) -> aead::Aad<Vec<u8>> {
        let mut aad = b"owlspace\0cloud-agents\0".to_vec();
        aad.extend_from_slice(self.org.as_bytes());
        aad.extend_from_slice(self.machine.as_bytes());
        aad.extend_from_slice(&self.key_version.to_be_bytes());
        aad.push(match purpose {
            Purpose::ApiKey => 1,
            Purpose::Webhook => 2,
        });
        aad.extend_from_slice(self.kind.as_str().as_bytes());
        aad.push(0);
        aad.extend_from_slice(self.base_url.as_bytes());
        aead::Aad::from(aad)
    }
}

pub(crate) struct EncryptionKey(aead::LessSafeKey);

impl EncryptionKey {
    pub(crate) fn derive(master: [u8; 32]) -> Self {
        let domain_key = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, &master),
            b"owlspace cloud managed agent secrets v1",
        );
        Self(aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_256_GCM, domain_key.as_ref())
                .expect("HMAC-SHA256 output is an AES-256 key"),
        ))
    }

    pub(crate) fn seal(
        &self,
        scope: &SecretScope<'_>,
        purpose: Purpose,
        secret: &[u8],
    ) -> Result<Vec<u8>> {
        let mut nonce = [0; aead::NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| AuthError::Internal)?;
        let mut contents = secret.to_vec();
        self.0
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                scope.aad(purpose),
                &mut contents,
            )
            .map_err(|_| AuthError::Internal)?;
        Ok([nonce.as_slice(), contents.as_slice()].concat())
    }

    pub(crate) fn open(
        &self,
        scope: &SecretScope<'_>,
        purpose: Purpose,
        envelope: &[u8],
    ) -> Result<Vec<u8>> {
        let (nonce, contents) = envelope
            .split_at_checked(aead::NONCE_LEN)
            .ok_or(AuthError::Internal)?;
        let mut contents = contents.to_vec();
        let nonce =
            aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| AuthError::Internal)?;
        let len = self
            .0
            .open_in_place(nonce, scope.aad(purpose), &mut contents)
            .map_err(|_| AuthError::Internal)?
            .len();
        contents.truncate(len);
        Ok(contents)
    }
}

pub(crate) fn base_url(kind: CloudProviderKind, input: Option<&str>) -> Result<String> {
    let fixed = match kind {
        CloudProviderKind::A13nService => None,
        CloudProviderKind::AnthropicManaged => Some("https://api.anthropic.com"),
        CloudProviderKind::OpenaiAgents => Some("https://api.openai.com"),
    };
    let raw = input.or(fixed).ok_or(AuthError::Invalid)?;
    // Test the raw authority as Url deliberately discards an empty userinfo component.
    let (_, rest) = raw.split_once("://").ok_or(AuthError::Invalid)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty()
        || authority.contains('@')
        || raw.contains('\\')
        || raw.chars().any(char::is_whitespace)
    {
        return Err(AuthError::Invalid);
    }
    let url = Url::parse(raw).map_err(|_| AuthError::Invalid)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(AuthError::Invalid);
    }
    let origin = url.origin().ascii_serialization();
    if let Some(expected) = fixed {
        if expected != origin || url.path() != "/" {
            return Err(AuthError::Invalid);
        }
        return Ok(origin);
    }
    Ok(format!("{origin}{}", url.path().trim_end_matches('/')))
}

pub(crate) fn api_key(input: &str) -> Result<&[u8]> {
    if input.is_empty() || input.len() > 8192 || !input.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(AuthError::Invalid);
    }
    Ok(input.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_envelope_checks_origin_scope_purpose_and_version() {
        let key = EncryptionKey::derive([42; 32]);
        let mut scope = SecretScope {
            org: Uuid::new_v4(),
            machine: Uuid::new_v4(),
            kind: CloudProviderKind::A13nService,
            base_url: "https://service.example",
            key_version: KEY_VERSION,
        };
        let secret = b"test-key-do-not-use";
        let envelope = key.seal(&scope, Purpose::ApiKey, secret).unwrap();
        assert_ne!(envelope, key.seal(&scope, Purpose::ApiKey, secret).unwrap());
        assert_eq!(
            key.open(&scope, Purpose::ApiKey, &envelope).unwrap(),
            secret
        );
        assert!(key.open(&scope, Purpose::Webhook, &envelope).is_err());
        let machine = scope.machine;
        scope.machine = Uuid::new_v4();
        assert!(key.open(&scope, Purpose::ApiKey, &envelope).is_err());
        scope.machine = machine;
        scope.key_version += 1;
        assert!(key.open(&scope, Purpose::ApiKey, &envelope).is_err());
        scope.key_version = KEY_VERSION;
        scope.base_url = "https://other.example";
        assert!(key.open(&scope, Purpose::ApiKey, &envelope).is_err());
    }

    #[test]
    fn cloud_url_policy_checks_syntax_and_fixed_provider_origins() {
        let a13n = CloudProviderKind::A13nService;
        assert_eq!(
            base_url(a13n, Some("http://LOCALHOST:80/")).unwrap(),
            "http://localhost"
        );
        assert_eq!(
            base_url(a13n, Some("https://[::1]:8080/")).unwrap(),
            "https://[::1]:8080"
        );
        assert_eq!(
            base_url(a13n, Some("https://ops.example.com/a13n/service/")).unwrap(),
            "https://ops.example.com/a13n/service"
        );
        for invalid in [
            "https://@example.com",
            "https://user@example.com",
            "https://example.com?",
            "https://example.com#",
            "https://example.com/path?key=no",
            "https://example.com/path#fragment",
            "file:///tmp/data",
            "https:///host",
            "https://host\\@other.org",
        ] {
            assert!(base_url(a13n, Some(invalid)).is_err(), "{invalid}");
        }
        let openai = CloudProviderKind::OpenaiAgents;
        assert_eq!(base_url(openai, None).unwrap(), "https://api.openai.com");
        assert!(base_url(openai, Some("https://api.openai.com.example.com")).is_err());
        assert!(base_url(openai, Some("https://api.openai.com/path")).is_err());
    }
}
