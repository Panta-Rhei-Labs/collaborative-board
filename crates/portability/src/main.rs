//! Full-instance snapshots. The sealed SQLite file doubles as the object index.
use object_store::{ObjectStore, aws::AmazonS3Builder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const DATABASE: &str = "board.sqlite3";
const MANIFEST: &str = "manifest.json";
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const USAGE: &str = "board-archive export DATABASE OBJECTS|--s3 BUNDLE\nboard-archive verify BUNDLE\nboard-archive import BUNDLE DESTINATION";

#[derive(Serialize, Deserialize)]
struct Manifest {
    version: u32,
    database_sha256: String,
    objects: usize,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let report = match args.as_slice() {
        [op, db, objects, out] if op == "export" => {
            let store = if objects == "--s3" {
                Source::s3()?
            } else {
                Source::Files(PathBuf::from(objects))
            };
            export(Path::new(db), store, Path::new(out)).await?
        }
        [op, bundle] if op == "verify" => load(Path::new(bundle), None).await?,
        [op, bundle, out] if op == "import" => {
            load(Path::new(bundle), Some(Path::new(out))).await?
        }
        [op] if op == "--help" => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return Err(USAGE.into()),
    };
    println!(
        "{} managed files verified, database SHA-256 {}",
        report.objects, report.database_sha256
    );
    Ok(())
}

fn regular(path: &Path) -> Result<fs::File> {
    if !path.symlink_metadata()?.is_file() {
        return Err("expected a regular file".into());
    }
    Ok(fs::File::open(path)?)
}

fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut regular(path)?, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

fn private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.write(true).create_new(true).open(path)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = private_file(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn private_dirs(recursive: bool) -> fs::DirBuilder {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
}

// Reserve a new private directory. A failed or interrupted operation never
// publishes its final manifest (export) or runnable database (import).
fn prepare(out: &Path) -> Result<PathBuf> {
    let builder = private_dirs(false);
    builder.create(out)?;
    let objects = out.join("objects");
    builder.create(&objects)?;
    Ok(objects)
}

async fn export(db: &Path, source: Source, out: &Path) -> Result<Manifest> {
    let options = SqliteConnectOptions::new().filename(db).read_only(true);
    let mut conn = SqliteConnection::connect_with(&options).await?;
    let dest = prepare(out)?;
    let snapshot = out.join(DATABASE);
    // SQLite accepts an empty destination. Reserve it with private permissions
    // before the engine writes any credentials or message content.
    private_file(&snapshot)?;
    // VACUUM INTO includes committed WAL content, even while the server runs.
    sqlx::query("VACUUM INTO ?1")
        .bind(snapshot.to_str().ok_or("invalid destination path")?)
        .execute(&mut conn)
        .await?;
    conn.close().await?;
    fs::File::options()
        .write(true)
        .open(&snapshot)?
        .sync_all()?;
    let objects = transfer(&snapshot, source, Some(&dest)).await?;
    let manifest = Manifest {
        version: 1,
        database_sha256: digest(&snapshot)?,
        objects,
    };
    write_new(&out.join(MANIFEST), &serde_json::to_vec_pretty(&manifest)?)?;
    Ok(manifest)
}

async fn load(bundle: &Path, out: Option<&Path>) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_reader(regular(&bundle.join(MANIFEST))?.take(4096))?;
    if manifest.version != 1 {
        return Err("unsupported archive version".into());
    }
    let source = bundle.join(DATABASE);
    let mut snapshot = source.clone();
    let dest = if let Some(out) = out {
        let dest = prepare(out)?;
        snapshot = out.join("database.partial");
        let mut f = private_file(&snapshot)?;
        io::copy(&mut regular(&source)?, &mut f)?;
        f.sync_all()?;
        Some(dest)
    } else {
        None
    };
    if digest(&snapshot)? != manifest.database_sha256 {
        return Err("database checksum mismatch".into());
    }
    let count = transfer(
        &snapshot,
        Source::Files(bundle.join("objects")),
        dest.as_deref(),
    )
    .await?;
    if count != manifest.objects {
        return Err("manifest file count mismatch".into());
    }
    if let Some(out) = out {
        fs::rename(snapshot, out.join(DATABASE))?;
    }
    Ok(manifest)
}

enum Source {
    Files(PathBuf),
    S3(Box<dyn ObjectStore>),
}

impl Source {
    fn s3() -> Result<Self> {
        let store = AmazonS3Builder::new()
            .with_bucket_name(env::var("BOARD_S3_BUCKET")?)
            .with_endpoint(env::var("BOARD_S3_ENDPOINT")?)
            .with_region(env::var("BOARD_S3_REGION")?)
            .with_access_key_id(env::var("BOARD_S3_ACCESS_KEY_ID")?)
            .with_secret_access_key(env::var("BOARD_S3_SECRET_ACCESS_KEY")?)
            .with_virtual_hosted_style_request(false)
            .build()?;
        Ok(Self::S3(Box::new(store)))
    }

    async fn read(&self, parts: [&str; 3], size: u64) -> Result<Vec<u8>> {
        match self {
            Self::Files(root) => {
                let mut path = root.clone();
                for part in parts {
                    if !path.symlink_metadata()?.is_dir() {
                        return Err("expected a real object directory".into());
                    }
                    path.push(part);
                }
                let mut bytes = Vec::new();
                regular(&path)?.take(size + 1).read_to_end(&mut bytes)?;
                Ok(bytes)
            }
            Self::S3(store) => {
                let object = store
                    .get(&object_store::path::Path::from_iter(parts))
                    .await?;
                if object.meta.size != size {
                    return Err("object store size mismatch".into());
                }
                Ok(object.bytes().await?.to_vec())
            }
        }
    }
}

async fn transfer(snapshot: &Path, store: Source, out: Option<&Path>) -> Result<usize> {
    let options = SqliteConnectOptions::new()
        .filename(snapshot)
        .read_only(true)
        .immutable(true);
    let mut conn = SqliteConnection::connect_with(&options).await?;
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&mut conn)
        .await?;
    if integrity != "ok"
        || sqlx::query("PRAGMA foreign_key_check")
            .fetch_optional(&mut conn)
            .await?
            .is_some()
    {
        return Err("SQLite integrity check failed".into());
    }
    // Reservations without bytes have no object yet. Include staged uploads
    // so a client can still finalize its artifact after a restart.
    let files: Vec<(String, String, String, i64, String)> = sqlx::query_as(
        "SELECT workspace_id, channel_id, id, size, sha256 FROM artifacts
         WHERE external_uri IS NULL AND (uploaded_at IS NOT NULL OR finalized_at IS NOT NULL)",
    )
    .fetch_all(&mut conn)
    .await?;
    conn.close().await?;
    for (workspace, channel, id, size, expected) in &files {
        let parts = [workspace.as_str(), channel.as_str(), id.as_str()];
        for part in parts {
            if part.is_empty()
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                return Err("invalid object key".into());
            }
        }
        let size = u64::try_from(*size)?;
        if size > MAX_BYTES {
            return Err("oversized artifact".into());
        }
        let bytes = store
            .read(parts, size)
            .await
            .map_err(|e| format!("reading managed artifact {id}: {e}"))?;
        if bytes.len() as u64 != size || hex::encode(Sha256::digest(&bytes)) != *expected {
            return Err(format!("artifact {id} failed verification").into());
        }
        if let Some(root) = out {
            let dir = root.join(workspace).join(channel);
            private_dirs(true).create(&dir)?;
            write_new(&dir.join(id), &bytes)?;
        }
    }
    Ok(files.len())
}
