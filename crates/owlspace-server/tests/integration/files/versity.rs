use rusty_s3::S3Action as _;
use testcontainers::{
    ContainerAsync, GenericImage, ImageExt,
    core::{IntoContainerPort, WaitFor},
    runners::AsyncRunner,
};
use uuid::Uuid;

pub(crate) const S3_KEY: &str = "owlspace";
pub(crate) const S3_SECRET: &str = "owlspace-test-secret";

pub(crate) struct Versity {
    pub server: ContainerAsync<GenericImage>,
    pub endpoint: reqwest::Url,
    pub bucket: String,
    pub client: reqwest::Client,
}

impl Versity {
    pub(crate) async fn start() -> Self {
        let server = GenericImage::new("versity/versitygw", "v1.9.0")
            .with_exposed_port(7070.tcp())
            .with_wait_for(WaitFor::message_on_stdout("Admin/S3 service listening on:"))
            .with_env_var("ROOT_ACCESS_KEY", S3_KEY)
            .with_env_var("ROOT_SECRET_KEY", S3_SECRET)
            .with_cmd(["--port", ":7070", "posix", "/tmp"])
            .start()
            .await
            .unwrap();
        let endpoint: reqwest::Url = format!(
            "http://{}:{}",
            server.get_host().await.unwrap(),
            server.get_host_port_ipv4(7070).await.unwrap()
        )
        .parse()
        .unwrap();
        let bucket = format!("files-{}", Uuid::new_v4());
        let region = "us-east-1";
        let client = reqwest::Client::new();
        let bucket_api = rusty_s3::Bucket::new(
            endpoint.clone(),
            rusty_s3::UrlStyle::Path,
            bucket.clone(),
            region,
        )
        .unwrap();
        let creds = rusty_s3::Credentials::new(S3_KEY, S3_SECRET);
        let sign_for = std::time::Duration::from_secs(30);
        let created = client
            .put(bucket_api.create_bucket(&creds).sign(sign_for))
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
        }
    }
}
