//! RFC 8291 encryption and RFC 8292 application server identification.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::header::{AUTHORIZATION, CONTENT_ENCODING, HeaderMap, HeaderValue};
use ring::{aead, agreement, error::Unspecified, hkdf, rand, signature};
use serde::Serialize;
use time::OffsetDateTime;

use crate::{inbox::NotificationCategory, outbound::OutboundUrl};

pub(crate) struct Vapid {
    signer: signature::EcdsaKeyPair,
    public: String,
    subject: String,
}

impl Vapid {
    pub(crate) fn new(public: &str, private: &str, subject: &str) -> Result<Self, Unspecified> {
        let point = decode::<65>(public)?;
        let scalar = decode::<32>(private)?;
        // ring derives the public point from the scalar and compares both components.
        let signer = signature::EcdsaKeyPair::from_private_key_and_public_key(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &scalar,
            &point,
            &rand::SystemRandom::new(),
        )
        .map_err(|_| Unspecified)?;
        if !valid_subject(subject) {
            return Err(Unspecified);
        }
        Ok(Self {
            signer,
            public: public.to_owned(),
            subject: subject.to_owned(),
        })
    }

    pub(crate) fn public_key(&self) -> &str {
        &self.public
    }

    pub(crate) fn headers(
        &self,
        url: &OutboundUrl,
        category: NotificationCategory,
    ) -> Result<HeaderMap, Unspecified> {
        #[derive(Serialize)]
        struct Claims<'a> {
            aud: String,
            exp: i64,
            sub: &'a str,
        }
        let claims = serde_json::to_vec(&Claims {
            aud: url.origin(),
            exp: OffsetDateTime::now_utc().unix_timestamp() + 12 * 3600,
            sub: &self.subject,
        })
        .map_err(|_| Unspecified)?;
        let jwt = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#),
            URL_SAFE_NO_PAD.encode(claims)
        );
        let sig = self
            .signer
            .sign(&rand::SystemRandom::new(), jwt.as_bytes())?;
        let value = format!(
            "vapid t={jwt}.{}, k={}",
            URL_SAFE_NO_PAD.encode(sig),
            self.public
        );
        let mut auth = HeaderValue::from_str(&value).map_err(|_| Unspecified)?;
        auth.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, auth);
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("aes128gcm"));
        headers.insert("ttl", HeaderValue::from_static("86400"));
        headers.insert(
            "urgency",
            HeaderValue::from_static(match category {
                NotificationCategory::NeedsAction => "high",
                NotificationCategory::Mention => "normal",
                NotificationCategory::System | NotificationCategory::Update => "low",
            }),
        );
        Ok(headers)
    }
}

fn valid_subject(subject: &str) -> bool {
    if subject
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return false;
    }
    if let Some(mailbox) = subject.strip_prefix("mailto:") {
        let address = mailbox.split('?').next().unwrap_or_default();
        return address.split_once('@').is_some_and(|(name, domain)| {
            !name.is_empty()
                && !domain.is_empty()
                && !domain.contains(['@', '/', '#'])
                && !name.contains(['/', '#'])
        });
    }
    subject
        .strip_prefix("https://")
        .is_some_and(|rest| !rest.starts_with('/'))
        && url::Url::parse(subject).is_ok_and(|url| url.host().is_some() && url.port() != Some(0))
}

pub(crate) fn decode<const N: usize>(encoded: &str) -> Result<[u8; N], Unspecified> {
    URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| Unspecified)?
        .try_into()
        .map_err(|_| Unspecified)
}

pub(crate) fn validate_subscriber(point: &[u8; 65]) -> Result<(), Unspecified> {
    let private = agreement::EphemeralPrivateKey::generate(
        &agreement::ECDH_P256,
        &rand::SystemRandom::new(),
    )?;
    agreement::agree_ephemeral(
        private,
        &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, point),
        |_| (),
    )
}

pub(crate) fn encrypt(point: &[u8], auth: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, Unspecified> {
    let rng = rand::SystemRandom::new();
    let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)?;
    let public = private.compute_public_key()?;
    let salt: [u8; 16] = rand::generate(&rng)?.expose();
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, point);
    agreement::agree_ephemeral(private, &peer, |shared| {
        seal(shared, &salt, auth, point, public.as_ref(), plaintext)
    })?
}

const RECORD_SIZE: u32 = 4096;

fn seal(
    shared: &[u8],
    salt: &[u8; 16],
    auth: &[u8],
    ua: &[u8],
    sender: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, Unspecified> {
    struct Length(usize);
    impl hkdf::KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    fn expand<const N: usize>(prk: &hkdf::Prk, info: &[&[u8]]) -> Result<[u8; N], Unspecified> {
        let mut out = [0; N];
        prk.expand(info, Length(N))?.fill(&mut out)?;
        Ok(out)
    }
    if plaintext.len() > RECORD_SIZE as usize - 86 - 17 {
        return Err(Unspecified);
    }
    let auth_prk = hkdf::Salt::new(hkdf::HKDF_SHA256, auth).extract(shared);
    let ikm = expand::<32>(&auth_prk, &[b"WebPush: info\0", ua, sender])?;
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(&ikm);
    let cek = expand::<16>(&prk, &[b"Content-Encoding: aes128gcm\0"])?;
    let nonce = expand::<12>(&prk, &[b"Content-Encoding: nonce\0"])?;
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek)?);
    let mut record = plaintext.to_vec();
    record.push(2);
    key.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::empty(),
        &mut record,
    )?;
    let mut body = Vec::with_capacity(86 + record.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(65);
    body.extend_from_slice(sender);
    body.extend_from_slice(&record);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_8291_appendix_a() {
        let shared = decode::<32>("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs").unwrap();
        let salt = decode::<16>("DGv6ra1nlYgDCS1FRnbzlw").unwrap();
        let auth = decode::<16>("BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        let ua = decode::<65>("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4").unwrap();
        let sender = decode::<65>("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8").unwrap();
        let expected = URL_SAFE_NO_PAD
            .decode(concat!(
                "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml",
                "mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT",
                "pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
            ))
            .unwrap();
        assert_eq!(
            seal(
                &shared,
                &salt,
                &auth,
                &ua,
                &sender,
                b"When I grow up, I want to be a watermelon"
            )
            .unwrap(),
            expected
        );
        let mut invalid = [0; 65];
        invalid[0] = 4;
        assert!(validate_subscriber(&invalid).is_err());
        assert!(validate_subscriber(&ua).is_ok());
    }
}
