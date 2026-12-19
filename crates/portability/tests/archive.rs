use sha2::{Digest, Sha256};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{fs, path::Path, process::Command};

fn run(dir: &Path, args: &[&str], success: bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_board-archive"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(
        out.status.success(),
        success,
        "{args:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
fn assert_private(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let meta = path.symlink_metadata().unwrap();
    let expected = if meta.is_dir() { 0o700 } else { 0o600 };
    assert_eq!(meta.permissions().mode() & 0o777, expected, "{path:?}");
    if meta.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            assert_private(&entry.unwrap().path());
        }
    }
}

#[tokio::test]
async fn snapshot_from_wal_and_restore_only_verified_evidence() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let path = dir.as_path();
    fs::create_dir(path).unwrap();
    fs::create_dir_all(path.join("objects/w/c")).unwrap();
    let file = path.join("objects/w/c/a");
    let url = format!("sqlite://{}", path.join("live.db").display());
    let pool = collaborative_board_storage::pool(&url).await.unwrap();
    collaborative_board_storage::migrate(&pool).await.unwrap();
    let mut db = pool.acquire().await.unwrap();
    sqlx::raw_sql("INSERT INTO workspaces VALUES ('w','Test');
        INSERT INTO channels(id,workspace_id,name,cursor) VALUES ('c','w','Project',1);
        INSERT INTO principals(id,workspace_id,name,role,token_hash) VALUES ('u','w','Tester','owner','synthetic');
        INSERT INTO events(channel_id,cursor,actor_id,operation,result) VALUES ('c',1,'u','post_message','{}');
        INSERT INTO receipts VALUES ('u','post_message','retry','c',1,x'01');
        INSERT INTO messages(channel_id,actor_id,body) VALUES ('c','u','hello');")
        .execute(&mut *db).await.unwrap();
    sqlx::query("INSERT INTO artifacts(id,workspace_id,channel_id,actor_id,filename,media_type,size,sha256,uploaded_at,finalized_at)
        VALUES('a','w','c','u','file','text/plain',3,?1,'t','t')")
        .bind(hex::encode(Sha256::digest(b"abc"))).execute(&mut *db).await.unwrap();
    run(path, &["export", "live.db", "objects", "missing"], false);
    assert!(!path.join("missing/manifest.json").exists());
    #[cfg(unix)]
    {
        let target = path.join("private-file");
        fs::write(&target, b"abc").unwrap();
        std::os::unix::fs::symlink(target, &file).unwrap();
        run(path, &["export", "live.db", "objects", "symlink"], false);
        assert!(!path.join("symlink/manifest.json").exists());
        fs::remove_file(&file).unwrap();
    }
    fs::write(file, b"abc").unwrap();
    run(path, &["export", "live.db", "objects", "archive"], true);
    sqlx::query("UPDATE channels SET cursor=2")
        .execute(&mut *db)
        .await
        .unwrap();
    drop(db);
    pool.close().await;
    run(path, &["verify", "archive"], true);
    run(path, &["import", "archive", "restored"], true);
    run(path, &["import", "archive", "restored"], false);
    #[cfg(unix)]
    for directory in ["archive", "restored", "missing", "symlink"] {
        assert_private(&path.join(directory));
    }
    let restored = SqliteConnectOptions::new()
        .filename(path.join("restored/board.sqlite3"))
        .read_only(true);
    let mut db = SqliteConnection::connect_with(&restored).await.unwrap();
    let values: (i64, String) = sqlx::query_as(
        "SELECT c.cursor,r.key FROM channels c JOIN receipts r ON r.channel_id=c.id",
    )
    .fetch_one(&mut db)
    .await
    .unwrap();
    assert_eq!(values, (1, "retry".into()));
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM search_fts WHERE search_fts MATCH 'hello' AND channel_id='c'",
    )
    .fetch_one(&mut db)
    .await
    .unwrap();
    assert_eq!(count, 1);
    db.close().await.unwrap();
    assert_eq!(
        fs::read(path.join("restored/objects/w/c/a")).unwrap(),
        b"abc"
    );
    fs::write(path.join("archive/objects/w/c/a"), b"xyz").unwrap();
    run(path, &["import", "archive", "corrupt"], false);
    assert!(!path.join("corrupt/board.sqlite3").exists());
    fs::write(path.join("archive/objects/w/c/a"), b"abc").unwrap();
    fs::write(path.join("archive/board.sqlite3"), b"incomplete").unwrap();
    run(path, &["verify", "archive"], false);
    fs::remove_dir_all(path).unwrap();
}
