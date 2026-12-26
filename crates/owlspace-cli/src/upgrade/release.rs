use std::{
    fs::File,
    io::{self, Write as _},
    time::Duration,
};

use owlspace_cli::state::UpgradeEndpoint;
use reqwest::{Client, StatusCode, Url, redirect};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use super::{Error, Settings, Source, Update};

const CDN: &str = "https://dl.owlspace.app/cli/";
const GITHUB: &str = "https://github.com/owlfoundry/owlspace/releases/";
const MANIFEST: &str = "release-manifest.json";
const SUMS: &str = "SHA256SUMS";
const META_LIMIT: u64 = 128 * 1024;
const ARCHIVE_LIMIT: u64 = 128 * 1024 * 1024;
const GITHUB_ASSETS: &[&str] = &[
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Release {
    update: Update,
    archive: String,
    sha: [u8; 32],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: Version,
    #[serde(default)]
    breaking: bool,
    min_auto_upgrade_from: Option<Version>,
    targets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    target: String,
    archive_name: String,
    sha256: String,
}

pub(super) fn release_target() -> String {
    let arch = std::env::consts::ARCH;
    let triple = if cfg!(windows) {
        "pc-windows-msvc"
    } else if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-musl"
    };
    format!("{arch}-{triple}")
}

fn parse_manifest(bytes: &[u8], target: &str) -> Result<Release, Error> {
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(|_| Error::Manifest)?;
    if !manifest.version.build.is_empty() {
        return Err(Error::Manifest);
    }
    let mut matching = manifest
        .targets
        .iter()
        .filter(|asset| asset.target == target);
    let asset = matching.next().ok_or(Error::Manifest)?;
    let extension = if target.ends_with("-windows-msvc") {
        "zip"
    } else {
        "tar.gz"
    };
    let archive = format!("owlspace-{}-{target}.{extension}", manifest.version);
    if matching.next().is_some() || asset.archive_name != archive {
        return Err(Error::Manifest);
    }
    Ok(Release {
        update: Update {
            version: manifest.version,
            breaking: manifest.breaking,
            min_from: manifest.min_auto_upgrade_from,
        },
        archive,
        sha: digest(&asset.sha256).ok_or(Error::Manifest)?,
    })
}

fn digest(value: &str) -> Option<[u8; 32]> {
    let mut digest = [0; 32];
    hex::decode_to_slice(value, &mut digest).ok()?;
    Some(digest)
}

fn checksum(bytes: &[u8], archive: &str) -> Result<[u8; 32], Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Checksum)?;
    let mut result = None;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (sha, name) = line
            .split_once(char::is_whitespace)
            .ok_or(Error::Checksum)?;
        let sha = digest(sha).ok_or(Error::Checksum)?;
        if name.trim_start().trim_start_matches('*') == archive && result.replace(sha).is_some() {
            return Err(Error::Checksum);
        }
    }
    result.ok_or(Error::Checksum)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Endpoint {
    Mirror(Url, Option<Source>),
    GitHub,
}

impl Endpoint {
    pub(super) fn route(settings: &Settings, installed: Option<Source>) -> Result<Self, Error> {
        if let Some(base) = &settings.base_url {
            return Ok(Self::Mirror(mirror_url(base)?, None));
        }
        Ok(match settings.source() {
            Source::Cdn => Self::cdn(),
            Source::Auto if installed == Some(Source::Cdn) => Self::cdn(),
            Source::Auto | Source::Github => Self::GitHub,
        })
    }

    fn cdn() -> Self {
        Self::Mirror(
            Url::parse(CDN).expect("constant CDN URL"),
            Some(Source::Cdn),
        )
    }

    pub(super) fn identity(&self) -> UpgradeEndpoint {
        match self {
            Self::Mirror(url, _) => UpgradeEndpoint::Mirror(url.to_string()),
            Self::GitHub => UpgradeEndpoint::Github,
        }
    }

    pub(super) fn description(&self) -> &str {
        match self {
            Self::Mirror(_, Some(Source::Cdn)) => "cdn",
            Self::Mirror(url, _) => url.as_str(),
            Self::GitHub => "github",
        }
    }

    fn client(&self) -> Result<Client, Error> {
        // A new client cannot inherit an OwlSpace bearer, cookies, or deployment headers.
        let redirects = if matches!(self, Self::GitHub) {
            redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 || !github_redirect(attempt.url()) {
                    // Surface rejected redirects as HTTP 3xx, never as CDN reachability errors.
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            })
        } else {
            redirect::Policy::none()
        };
        Client::builder()
            .no_proxy()
            .redirect(redirects)
            .connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(60))
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|_| Error::Request)
    }

    fn url(&self, file: &str, version: Option<&Version>) -> Result<Url, Error> {
        match self {
            Self::Mirror(base, _) => base.join(&match version {
                Some(version) => format!("v{version}/{file}"),
                None => format!("latest/{file}"),
            }),
            Self::GitHub => Url::parse(&match version {
                Some(version) => format!("{GITHUB}download/v{version}/{file}"),
                None => format!("{GITHUB}latest/download/{file}"),
            }),
        }
        .map_err(|_| Error::Manifest)
    }
}

fn github_redirect(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.password().is_none()
        && url.username().is_empty()
        && url.host_str().is_some_and(|host| {
            GITHUB_ASSETS.contains(&host)
                || (host == "github.com"
                    && url
                        .path()
                        .starts_with("/owlfoundry/owlspace/releases/download/"))
        })
}

fn mirror_url(input: &str) -> Result<Url, Error> {
    if input.chars().any(char::is_whitespace) || input.contains('\\') {
        return Err(Error::MirrorUrl);
    }
    let mut url = Url::parse(input).map_err(|_| Error::MirrorUrl)?;
    if url.host().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.password().is_some()
        || !url.username().is_empty()
        || !(url.scheme() == "https" || (url.scheme() == "http" && loopback_host(&url)))
    {
        return Err(Error::MirrorUrl);
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|()| Error::MirrorUrl)?
            .push("");
    }
    Ok(url)
}

fn loopback_host(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

fn request_error(error: &reqwest::Error) -> Error {
    if error.is_connect() || error.is_timeout() || error.is_body() {
        Error::Unreachable
    } else {
        Error::Request
    }
}

async fn download(
    client: &Client,
    url: Url,
    limit: u64,
    output: &mut impl io::Write,
) -> Result<[u8; 32], Error> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| request_error(&error))?;
    if !response.status().is_success() {
        return Err(
            if matches!(
                response.status(),
                StatusCode::BAD_GATEWAY
                    | StatusCode::SERVICE_UNAVAILABLE
                    | StatusCode::GATEWAY_TIMEOUT
            ) {
                Error::Unreachable
            } else {
                Error::Response(response.status().as_u16())
            },
        );
    }
    if response.content_length().is_some_and(|n| n > limit) {
        return Err(Error::TooLarge);
    }
    let mut bytes = 0;
    let mut sha = Sha256::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| request_error(&error))?
    {
        bytes += chunk.len() as u64;
        if bytes > limit {
            return Err(Error::TooLarge);
        }
        sha.update(&chunk);
        output.write_all(&chunk)?;
    }
    Ok(sha.finalize().into())
}

pub(super) struct Fetched {
    pub update: Update,
    pub archive: Option<File>,
    pub wrapper: String,
    pub installed_source: Option<Source>,
}

async fn fetch_from(
    endpoint: &Endpoint,
    want_archive: &impl Fn(&Update) -> bool,
) -> Result<Fetched, Error> {
    let client = endpoint.client()?;
    let mut manifest = Vec::new();
    download(
        &client,
        endpoint.url(MANIFEST, None)?,
        META_LIMIT,
        &mut manifest,
    )
    .await?;
    let release = parse_manifest(&manifest, &release_target())?;
    let version = Some(&release.update.version);
    let mut sums = Vec::new();
    download(&client, endpoint.url(SUMS, version)?, META_LIMIT, &mut sums).await?;
    let checked = checksum(&sums, &release.archive)
        .map_err(|error| error.at_version(&release.update.version))?;
    if checked != release.sha {
        return Err(Error::Checksum.at_version(&release.update.version));
    }
    let archive = if want_archive(&release.update) {
        let mut file = tempfile::tempfile()?;
        let actual = download(
            &client,
            endpoint.url(&release.archive, version)?,
            ARCHIVE_LIMIT,
            &mut file,
        )
        .await
        .map_err(|error| {
            if matches!(error, Error::TooLarge) {
                error.at_version(&release.update.version)
            } else {
                error
            }
        })?;
        if actual != release.sha {
            return Err(Error::Checksum.at_version(&release.update.version));
        }
        file.flush()?;
        Some(file)
    } else {
        None
    };
    let wrapper = release
        .archive
        .strip_suffix(if cfg!(windows) { ".zip" } else { ".tar.gz" })
        .ok_or(Error::Manifest)?
        .to_owned();
    let installed_source = match endpoint {
        Endpoint::Mirror(_, source) => *source,
        Endpoint::GitHub => Some(Source::Github),
    };
    Ok(Fetched {
        update: release.update,
        archive,
        wrapper,
        installed_source,
    })
}

pub(super) async fn fetch(
    endpoint: &Endpoint,
    want_archive: impl Fn(&Update) -> bool,
) -> Result<Fetched, Error> {
    fetch_from(endpoint, &want_archive).await
}

pub(super) fn valid_mirror(value: &str, https_only: bool) -> Result<(), Error> {
    let url = mirror_url(value)?;
    if https_only && (!value.starts_with("https://") || url.scheme() != "https") {
        return Err(Error::MirrorUrl);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
