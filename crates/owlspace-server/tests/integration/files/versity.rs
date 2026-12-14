use std::{env, time::Duration};

use rusty_s3::S3Action as _;
use testcontainers::{
    ContainerAsync, GenericImage, ImageExt,
    core::{IntoContainerPort, WaitFor},
    runners::AsyncRunner,
};
use tokio::sync::OnceCell;
use uuid::Uuid;

pub(crate) const S3_KEY: &str = "owlspace";
pub(crate) const S3_SECRET: &str = "owlspace-test-secret";
const SIGN_FOR: Duration = Duration::from_secs(30);
static SHARED_READY: OnceCell<()> = OnceCell::const_new();

pub(crate) struct Versity {
    pub server: Option<ContainerAsync<GenericImage>>,
    pub endpoint: reqwest::Url,
    pub bucket: String,
    pub client: reqwest::Client,
    pub access_key: String,
    pub secret_key: String,
}

impl Versity {
    pub(crate) async fn start() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let (server, endpoint, access_key, secret_key) = if let Some(endpoint) =
            env::var_os("OWLSPACE_TEST_S3_ENDPOINT")
        {
            let endpoint = endpoint
                .to_str()
                .unwrap()
                .parse()
                .expect("valid test S3 URL");
            let access_key = env::var("OWLSPACE_TEST_S3_ACCESS_KEY").expect("test S3 access key");
            let secret_key = env::var("OWLSPACE_TEST_S3_SECRET_KEY").expect("test S3 secret key");
            SHARED_READY
                .get_or_init(|| wait_for_s3(&client, &endpoint))
                .await;
            (None, endpoint, access_key, secret_key)
        } else {
            let server = GenericImage::new("versity/versitygw", "v1.9.0")
                .with_exposed_port(7070.tcp())
                .with_wait_for(WaitFor::message_on_stdout("Admin/S3 service listening on:"))
                .with_env_var("ROOT_ACCESS_KEY", S3_KEY)
                .with_env_var("ROOT_SECRET_KEY", S3_SECRET)
                .with_cmd(["--port", ":7070", "posix", "/tmp"])
                .start()
                .await
                .unwrap();
            let endpoint = format!(
                "http://{}:{}",
                server.get_host().await.unwrap(),
                server.get_host_port_ipv4(7070).await.unwrap()
            )
            .parse()
            .unwrap();
            wait_for_s3(&client, &endpoint).await;
            (Some(server), endpoint, S3_KEY.into(), S3_SECRET.into())
        };
        let bucket = format!("files-{}", Uuid::new_v4());
        let bucket_api = rusty_s3::Bucket::new(
            endpoint.clone(),
            rusty_s3::UrlStyle::Path,
            bucket.clone(),
            "us-east-1",
        )
        .unwrap();
        let creds = rusty_s3::Credentials::new(&access_key, &secret_key);
        let created = client
            .put(bucket_api.create_bucket(&creds).sign(SIGN_FOR))
            .send()
            .await
            .unwrap();
        assert!(
            created.status().is_success(),
            "bucket creation failed: {}",
            created.text().await.unwrap()
        );
        Self {
            server,
            endpoint,
            bucket,
            client,
            access_key,
            secret_key,
        }
    }
}

async fn wait_for_s3(client: &reqwest::Client, endpoint: &reqwest::Url) {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            // An unsigned request is expected to be rejected by the S3 handler.
            if let Ok(response) = client.get(endpoint.clone()).send().await
                && (response.status().is_success() || response.status().as_u16() == 403)
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("Versity gateway serves HTTP");
}
