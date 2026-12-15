use std::{collections::BTreeMap, sync::Arc};

use owlspace_types::connectors::{ConnectorAuthKind, ConnectorCredentials};
use reqwest::header::{AUTHORIZATION, HeaderName, HeaderValue};
use ring::{
    aead,
    error::Unspecified,
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use super::Error;

pub(super) const KEY_VERSION: i16 = 1;
const DOMAIN: &[u8] = b"owlspace connector secrets v1";

#[derive(Clone)]
pub(super) struct Key(Arc<aead::LessSafeKey>);

pub(super) struct Binding<'a> {
    pub organization_id: Uuid,
    pub connector_id: Uuid,
    pub key_version: i16,
    pub auth_kind: ConnectorAuthKind,
    pub endpoint_url: &'a str,
}

impl Binding<'_> {
    fn aad(&self, flow_state: Option<&[u8; 32]>) -> aead::Aad<Vec<u8>> {
        let mut bytes = DOMAIN.to_vec();
        if let Some(state) = flow_state {
            bytes.extend(b"\0oauth-flow\0");
            bytes.extend(state);
        }
        bytes.extend(self.organization_id.as_bytes());
        bytes.extend(self.connector_id.as_bytes());
        bytes.extend(self.key_version.to_be_bytes());
        bytes.extend(self.auth_kind.as_str().as_bytes());
        bytes.push(0);
        bytes.extend(self.endpoint_url.as_bytes());
        aead::Aad::from(bytes)
    }
}

impl Key {
    pub(super) fn new(master: [u8; 32]) -> Result<Self, Unspecified> {
        let subkey = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &master), DOMAIN);
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, subkey.as_ref())?;
        Ok(Self(Arc::new(aead::LessSafeKey::new(key))))
    }

    pub(super) fn seal<T: Serialize>(
        &self,
        binding: &Binding<'_>,
        flow_state: Option<&[u8; 32]>,
        value: &T,
    ) -> Result<Vec<u8>, Error> {
        self.seal_with_aad(binding.aad(flow_state), value)
    }

    pub(super) fn seal_composio_key(
        &self,
        organization: Uuid,
        value: &str,
    ) -> Result<Vec<u8>, Error> {
        self.seal_with_aad(composio_key_aad(organization, KEY_VERSION), &value)
    }

    fn seal_with_aad<T: Serialize>(
        &self,
        aad: aead::Aad<Vec<u8>>,
        value: &T,
    ) -> Result<Vec<u8>, Error> {
        let mut bytes = serde_json::to_vec(value).map_err(|_| Error::Encryption)?;
        let mut nonce = [0; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| Error::Encryption)?;
        self.0
            .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aad, &mut bytes)
            .map_err(|_| Error::Encryption)?;
        let mut envelope = nonce.to_vec();
        envelope.extend(bytes);
        Ok(envelope)
    }

    pub(super) fn open<T: DeserializeOwned>(
        &self,
        binding: &Binding<'_>,
        flow_state: Option<&[u8; 32]>,
        envelope: &[u8],
    ) -> Result<T, Error> {
        if binding.key_version != KEY_VERSION {
            return Err(Error::Encryption);
        }
        self.open_with_aad(binding.aad(flow_state), envelope)
    }

    pub(super) fn open_composio_key(
        &self,
        organization: Uuid,
        key_version: i16,
        envelope: &[u8],
    ) -> Result<String, Error> {
        if key_version != KEY_VERSION {
            return Err(Error::Encryption);
        }
        self.open_with_aad(composio_key_aad(organization, key_version), envelope)
    }

    fn open_with_aad<T: DeserializeOwned>(
        &self,
        aad: aead::Aad<Vec<u8>>,
        envelope: &[u8],
    ) -> Result<T, Error> {
        let (nonce, bytes) = envelope.split_at_checked(12).ok_or(Error::Encryption)?;
        let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| Error::Encryption)?;
        let mut bytes = bytes.to_vec();
        let plaintext = self
            .0
            .open_in_place(nonce, aad, &mut bytes)
            .map_err(|_| Error::Encryption)?;
        serde_json::from_slice(plaintext).map_err(|_| Error::Encryption)
    }
}

fn composio_key_aad(organization: Uuid, key_version: i16) -> aead::Aad<Vec<u8>> {
    let mut bytes = b"owlspace organization composio key v1".to_vec();
    bytes.extend(organization.as_bytes());
    bytes.extend(key_version.to_be_bytes());
    aead::Aad::from(bytes)
}

#[derive(Default)]
pub(super) struct Headers(pub Vec<(HeaderName, HeaderValue)>, Vec<String>);

impl Headers {
    pub(super) fn from_values(entries: BTreeMap<String, String>) -> Result<Self, Error> {
        let mut headers = Vec::with_capacity(entries.len());
        for (name, value) in entries {
            let name = HeaderName::try_from(name)
                .map_err(|_| Error::Invalid("invalid credential header name"))?;
            let mut value = HeaderValue::try_from(value)
                .map_err(|_| Error::Invalid("invalid credential header value"))?;
            value.set_sensitive(true);
            headers.push((name, value));
        }
        Ok(Self(headers, Vec::new()))
    }

    pub(super) fn oauth(access_token: &str, mut secrets: Vec<String>) -> Result<Self, Error> {
        let mut headers = Self::from_values(BTreeMap::from([(
            "authorization".to_owned(),
            format!("Bearer {access_token}"),
        )]))?;
        secrets.push(access_token.to_owned());
        headers.1 = secrets;
        Ok(headers)
    }

    pub(super) fn echoes(&self, text: &str) -> bool {
        self.1.iter().any(|secret| {
            // Short OAuth values can coincide with ordinary substrings, but an exact echo is secret.
            text == secret || (secret.len() >= 12 && text.contains(secret))
        }) || self.0.iter().any(|(name, value)| {
            let Ok(value) = value.to_str() else {
                return false;
            };
            let secret = if *name == AUTHORIZATION {
                value.strip_prefix("Bearer ").unwrap_or(value)
            } else {
                value
            };
            // Short ordinary header settings commonly appear in unrelated JSON fields.
            (secret.len() >= 12 && text.contains(secret))
                || (!self.1.is_empty() && *name == AUTHORIZATION && text == value)
        })
    }
}

fn valid_custom_name(name: &str) -> bool {
    !matches!(
        name,
        "connection"
            | "keep-alive"
            | "proxy-connection"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "host"
            | "content-length"
            | "content-encoding"
            | "accept"
            | "content-type"
            | "last-event-id"
    ) && !name.starts_with("mcp-")
}

pub(super) fn encrypt(
    key: Option<&Key>,
    binding: &Binding<'_>,
    credentials: Option<ConnectorCredentials>,
) -> Result<(Option<Vec<u8>>, Vec<String>), Error> {
    let entries = match (binding.auth_kind, credentials) {
        (ConnectorAuthKind::None, None) => return Ok((None, Vec::new())),
        (
            ConnectorAuthKind::Bearer,
            Some(ConnectorCredentials {
                bearer: Some(token),
                custom_headers: None,
                oauth_client: None,
            }),
        ) if !token.is_empty()
            && token.len() <= 4096
            && token.bytes().all(|b| b.is_ascii_graphic()) =>
        {
            BTreeMap::from([("authorization".to_owned(), format!("Bearer {token}"))])
        }
        (
            ConnectorAuthKind::CustomHeaders,
            Some(ConnectorCredentials {
                bearer: None,
                custom_headers: Some(headers),
                oauth_client: None,
            }),
        ) if !headers.is_empty() && headers.len() <= 16 => {
            let mut normalized = BTreeMap::new();
            for (name, value) in headers {
                let name = name.to_ascii_lowercase();
                if name.len() > 128
                    || !valid_custom_name(&name)
                    || value.is_empty()
                    || value.len() > 4096
                    || !value.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
                    || value.trim() != value
                    || normalized.insert(name, value).is_some()
                {
                    return Err(Error::Invalid(
                        "invalid or reserved custom credential header",
                    ));
                }
            }
            normalized
        }
        _ => {
            return Err(Error::Invalid(
                "credentials must match auth_kind; re-enter them after changing the endpoint or authentication",
            ));
        }
    };
    let header_names = if binding.auth_kind == ConnectorAuthKind::CustomHeaders {
        entries.keys().cloned().collect()
    } else {
        Vec::new()
    };
    Headers::from_values(entries.clone())?;
    let secret = key
        .ok_or(Error::Encryption)?
        .seal(binding, None, &entries)?;
    Ok((Some(secret), header_names))
}
