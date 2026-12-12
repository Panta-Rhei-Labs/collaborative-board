use std::{env, sync::Arc, time::Duration};

use axum::body::Bytes;
use object_store::{ObjectStore, aws::AmazonS3Builder, local::LocalFileSystem, path::Path};
use sha2::{Digest, Sha256};
use tokio::time::timeout;

use crate::{Error, Result};

pub(super) const MAX_BYTES: usize = 16 * 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct Storage(Arc<dyn ObjectStore>);

impl Storage {
    pub fn from_env() -> Result<Self> {
        fn setting(key: &str) -> Result<String> {
            env::var(key)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| Error::bad("missing_s3_configuration"))
        }

        if env::var_os("BOARD_S3_BUCKET").is_some() {
            let store = AmazonS3Builder::new()
                .with_bucket_name(setting("BOARD_S3_BUCKET")?)
                .with_endpoint(setting("BOARD_S3_ENDPOINT")?)
                .with_region(setting("BOARD_S3_REGION")?)
                .with_access_key_id(setting("BOARD_S3_ACCESS_KEY_ID")?)
                .with_secret_access_key(setting("BOARD_S3_SECRET_ACCESS_KEY")?)
                .with_virtual_hosted_style_request(false)
                .with_allow_http(false)
                .build()
                .map_err(|_| Error::bad("invalid_s3_configuration"))?;
            return Ok(Self(Arc::new(store)));
        }

        let root = env::var_os("BOARD_STORAGE").unwrap_or_else(|| "./data/objects".into());
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .recursive(true)
            .create(&root)
            .map_err(|_| Error::internal())?;
        LocalFileSystem::new_with_prefix(root)
            .map(|store| Self(Arc::new(store)))
            .map_err(|_| Error::internal())
    }

    pub(super) async fn put(&self, path: &Path, bytes: Bytes) -> Result<()> {
        timeout(IO_TIMEOUT, self.0.put(path, bytes.into()))
            .await
            .map_err(|_| Error::internal())?
            .map_err(|_| Error::internal())?;
        Ok(())
    }

    pub(super) async fn verified(&self, path: &Path, size: i64, digest: &str) -> Result<Bytes> {
        timeout(IO_TIMEOUT, async {
            let object = self.0.get(path).await.map_err(|_| Error::internal())?;
            if object.meta.size != size as u64 || object.meta.size > MAX_BYTES as u64 {
                return Err(Error::conflict("artifact_integrity"));
            }
            let bytes = object.bytes().await.map_err(|_| Error::internal())?;
            if !matches_digest(&bytes, size, digest) {
                return Err(Error::conflict("artifact_integrity"));
            }
            Ok(bytes)
        })
        .await
        .map_err(|_| Error::internal())?
    }
}

pub(super) fn matches_digest(bytes: &Bytes, size: i64, digest: &str) -> bool {
    bytes.len() as i64 == size && hex::encode(Sha256::digest(bytes)) == digest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn corrupted_objects_cannot_be_published_or_downloaded() {
        let storage = Storage(Arc::new(object_store::memory::InMemory::new()));
        let path = Path::from("objects/example");
        let digest = hex::encode(Sha256::digest(b"abc"));
        storage
            .put(&path, Bytes::from_static(b"abc"))
            .await
            .unwrap();
        assert_eq!(storage.verified(&path, 3, &digest).await.unwrap(), "abc");
        assert!(storage.verified(&path, 4, &digest).await.is_err());
        storage
            .put(&path, Bytes::from_static(b"bad"))
            .await
            .unwrap();
        assert!(storage.verified(&path, 3, &digest).await.is_err());
    }
}
