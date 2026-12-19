use collaborative_board_storage::{is_current, migrate, pool};
use sqlx::SqlitePool;
use uuid::Uuid;

async fn matches(db: &SqlitePool, needle: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM search_fts WHERE search_fts MATCH ?1")
        .bind(needle)
        .fetch_one(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn durable_search_follows_edits_and_cascades() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("board-{}.sqlite", Uuid::new_v4()));
    let url = format!("sqlite://{}", path.display());
    let db = pool(&url).await?;
    migrate(&db).await?;
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&db)
        .await?;
    assert_eq!(mode, "wal");
    sqlx::raw_sql(
        "INSERT INTO workspaces(id,name) VALUES ('w','Lab');
         INSERT INTO channels(id,workspace_id,name) VALUES ('c','w','Project'),('d','w','Other');
         INSERT INTO principals(id,workspace_id,role,name,token_hash) VALUES ('p','w','owner','P','fixture');
         INSERT INTO ideas(id,channel_id,owner_id,title,hypothesis) VALUES ('i','c','p','experiment','original');
         INSERT INTO messages(channel_id,idea_id,actor_id,body) VALUES ('c','i','p','experiment');
         INSERT INTO messages(channel_id,actor_id,body) VALUES ('d','p','experiment');
         INSERT INTO experiments(channel_id,idea_id,actor_id,outcome,summary,metrics)
            VALUES ('c','i','p','completed','experiment','[]');
         INSERT INTO handoffs(channel_id,idea_id,actor_id,recipient_id,revision,question,next_action,summary,source_ids)
            VALUES ('c','i','p','p',2,'why?','review','experiment','[\"i\"]');",
    ).execute(&db).await?;
    assert!(sqlx::query("INSERT INTO messages(channel_id,idea_id,actor_id,body) VALUES ('d','i','p','wrong project')").execute(&db).await.is_err());
    assert_eq!(matches(&db, "perim").await, 5);
    assert_eq!(matches(&db, "original").await, 1);
    sqlx::query("UPDATE ideas SET hypothesis='revised' WHERE id='i'")
        .execute(&db)
        .await?;
    assert_eq!(matches(&db, "original").await, 0);
    db.close().await;
    let db = pool(&url).await?;
    migrate(&db).await?;
    assert_eq!(matches(&db, "revised").await, 1);
    sqlx::query("DELETE FROM channels WHERE id='c'")
        .execute(&db)
        .await?;
    assert_eq!(matches(&db, "perim").await, 1);
    assert_eq!(matches(&db, "revised").await, 0);
    assert!(is_current(&db).await?);
    sqlx::query("UPDATE _sqlx_migrations SET checksum = zeroblob(48)")
        .execute(&db)
        .await?;
    assert!(!is_current(&db).await?);
    db.close().await;
    std::fs::remove_file(path)?;
    Ok(())
}
