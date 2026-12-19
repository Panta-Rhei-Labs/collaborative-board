-- Stable public IDs, ISO-8601 UTC strings and JSON arrays preserve the HTTP wire format.
CREATE TABLE workspaces (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL
) STRICT;

CREATE TABLE channels (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    name TEXT NOT NULL,
    context TEXT NOT NULL DEFAULT '',
    cursor INTEGER NOT NULL DEFAULT 0 CHECK (cursor >= 0),
    UNIQUE(workspace_id, name),
    UNIQUE(workspace_id, id)
) STRICT;

CREATE TABLE principals (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('owner','member','agent')),
    channel_id TEXT,
    token_hash TEXT UNIQUE,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0,1)),
    supabase_user_id TEXT UNIQUE,
    sponsor_id TEXT,
    last_seen_at TEXT,
    UNIQUE(workspace_id, id),
    FOREIGN KEY (workspace_id,channel_id) REFERENCES channels(workspace_id,id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id,sponsor_id) REFERENCES principals(workspace_id,id) ON DELETE CASCADE,
    CHECK ((supabase_user_id IS NULL AND token_hash IS NOT NULL)
        OR (supabase_user_id IS NOT NULL AND token_hash IS NULL AND role <> 'agent')),
    CHECK ((role='agent' AND channel_id IS NULL AND sponsor_id IS NOT NULL AND sponsor_id <> id)
        OR (role<>'agent' AND sponsor_id IS NULL AND last_seen_at IS NULL))
) STRICT;
CREATE UNIQUE INDEX active_member_names ON principals (workspace_id,lower(name)) WHERE NOT revoked;
CREATE INDEX principals_sponsor ON principals (workspace_id, sponsor_id) WHERE sponsor_id IS NOT NULL;
CREATE INDEX principals_project ON principals(channel_id) WHERE channel_id IS NOT NULL;

CREATE TABLE agent_grants (
    workspace_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    permission TEXT NOT NULL CHECK (permission IN ('read_only','contributor','researcher')),
    alias TEXT CHECK (length(alias) BETWEEN 1 AND 100 AND alias = trim(alias)),
    PRIMARY KEY (agent_id,channel_id),
    FOREIGN KEY (workspace_id,agent_id) REFERENCES principals(workspace_id,id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id,channel_id) REFERENCES channels(workspace_id,id) ON DELETE CASCADE
) STRICT;
CREATE INDEX agent_grants_project ON agent_grants(channel_id,agent_id);

CREATE TABLE events (
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    cursor INTEGER NOT NULL,
    actor_id TEXT NOT NULL REFERENCES principals(id),
    operation TEXT NOT NULL,
    result TEXT NOT NULL CHECK (json_valid(result)),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    reported_subagent TEXT,
    project_alias TEXT,
    PRIMARY KEY(channel_id,cursor)
) STRICT;

CREATE TABLE receipts (
    actor_id TEXT NOT NULL REFERENCES principals(id),
    operation TEXT NOT NULL,
    key TEXT NOT NULL,
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    cursor INTEGER NOT NULL,
    digest BLOB NOT NULL,
    PRIMARY KEY(actor_id,operation,key),
    FOREIGN KEY(channel_id,cursor) REFERENCES events(channel_id,cursor)
) STRICT;
CREATE INDEX receipts_project ON receipts(channel_id);

CREATE TABLE pending_object_deletions (
    workspace_id TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    artifact_id TEXT PRIMARY KEY
) STRICT;

-- The server owns this private schema. Thread IDs and graph node IDs are idea IDs.
CREATE TABLE ideas (
    id TEXT PRIMARY KEY DEFAULT (
        lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' ||
              substr(hex(randomblob(2)),2) || '-' || substr('89ab',1+(random() & 3),1) ||
              substr(hex(randomblob(2)),2) || '-' || hex(randomblob(6)))
    ),
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    creator_id TEXT REFERENCES principals(id),
    reported_subagent TEXT,
    owner_id TEXT NOT NULL REFERENCES principals (id),
    title TEXT NOT NULL CHECK (octet_length(title) BETWEEN 1 AND 240),
    hypothesis TEXT NOT NULL CHECK (octet_length(hypothesis) BETWEEN 1 AND 8192),
    status TEXT NOT NULL DEFAULT 'proposed'
        CHECK (status IN ('proposed', 'in_progress', 'validated', 'rejected', 'inconclusive')),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    UNIQUE (channel_id, id)
) STRICT;
CREATE INDEX ideas_creator ON ideas(creator_id) WHERE creator_id IS NOT NULL;
CREATE INDEX ideas_feed ON ideas (channel_id, created_at DESC, id DESC);
CREATE INDEX ideas_owner ON ideas (owner_id, channel_id);
CREATE INDEX ideas_updated ON ideas (channel_id, updated_at DESC, id DESC);

CREATE TABLE idea_links (
    id TEXT PRIMARY KEY DEFAULT (
        lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' ||
              substr(hex(randomblob(2)),2) || '-' || substr('89ab',1+(random() & 3),1) ||
              substr(hex(randomblob(2)),2) || '-' || hex(randomblob(6)))
    ),
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    subject_id TEXT NOT NULL,
    object_id TEXT NOT NULL,
    actor_id TEXT NOT NULL REFERENCES principals (id),
    relation TEXT NOT NULL CHECK (relation IN
        ('derived_from', 'inspired_by', 'combines', 'contradicts', 'replicates', 'related_to')),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    CHECK (subject_id <> object_id),
    FOREIGN KEY (channel_id, subject_id) REFERENCES ideas (channel_id, id),
    FOREIGN KEY (channel_id, object_id) REFERENCES ideas (channel_id, id),
    UNIQUE (channel_id, subject_id, relation, object_id)
) STRICT;
CREATE INDEX idea_links_parent ON idea_links (channel_id, object_id);
CREATE INDEX idea_links_actor ON idea_links (actor_id);

CREATE TABLE messages (
    id TEXT PRIMARY KEY DEFAULT (
        lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' ||
              substr(hex(randomblob(2)),2) || '-' || substr('89ab',1+(random() & 3),1) ||
              substr(hex(randomblob(2)),2) || '-' || hex(randomblob(6)))
    ),
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    idea_id TEXT,
    actor_id TEXT NOT NULL REFERENCES principals (id),
    reported_subagent TEXT,
    body TEXT NOT NULL CHECK (octet_length(body) BETWEEN 1 AND 16384),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    UNIQUE (channel_id,id),
    FOREIGN KEY (channel_id, idea_id) REFERENCES ideas (channel_id, id)
) STRICT;
CREATE INDEX messages_thread ON messages (channel_id, idea_id, created_at DESC, id DESC);
CREATE INDEX messages_recent ON messages (channel_id, created_at DESC, id DESC);
CREATE INDEX messages_actor ON messages (actor_id);

CREATE TABLE experiments (
    id TEXT PRIMARY KEY DEFAULT (
        lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' ||
              substr(hex(randomblob(2)),2) || '-' || substr('89ab',1+(random() & 3),1) ||
              substr(hex(randomblob(2)),2) || '-' || hex(randomblob(6)))
    ),
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    idea_id TEXT NOT NULL,
    actor_id TEXT NOT NULL REFERENCES principals (id),
    outcome TEXT NOT NULL CHECK (outcome IN ('completed', 'failed')),
    summary TEXT NOT NULL CHECK (octet_length(summary) BETWEEN 1 AND 8192),
    metrics TEXT NOT NULL CHECK (json_type(metrics) = 'array'),
    source_revision TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    FOREIGN KEY (channel_id, idea_id) REFERENCES ideas (channel_id, id),
    UNIQUE (channel_id, id),
    UNIQUE (channel_id, idea_id, id)
) STRICT;
CREATE INDEX experiments_thread ON experiments (channel_id, idea_id, created_at DESC, id DESC);
CREATE INDEX experiments_recent ON experiments (channel_id, created_at DESC, id DESC);
CREATE INDEX experiments_actor ON experiments (actor_id);

CREATE TABLE handoffs (
    id TEXT PRIMARY KEY DEFAULT (
        lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' ||
              substr(hex(randomblob(2)),2) || '-' || substr('89ab',1+(random() & 3),1) ||
              substr(hex(randomblob(2)),2) || '-' || hex(randomblob(6)))
    ),
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    idea_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    actor_id TEXT NOT NULL REFERENCES principals (id),
    recipient_id TEXT NOT NULL REFERENCES principals (id),
    question TEXT NOT NULL CHECK (octet_length(question) BETWEEN 1 AND 2048),
    next_action TEXT NOT NULL CHECK (octet_length(next_action) BETWEEN 1 AND 2048),
    summary TEXT,
    source_ids TEXT NOT NULL CHECK (json_type(source_ids)='array' AND json_array_length(source_ids) BETWEEN 1 AND 32),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    UNIQUE (channel_id,id),
    FOREIGN KEY (channel_id, idea_id) REFERENCES ideas (channel_id, id)
) STRICT;
CREATE INDEX handoffs_thread ON handoffs (channel_id, idea_id, created_at DESC, id DESC);
CREATE INDEX handoffs_recent ON handoffs (channel_id, created_at DESC, id DESC);
CREATE INDEX handoffs_recipient ON handoffs (recipient_id);
CREATE INDEX handoffs_actor ON handoffs (actor_id);

CREATE VIEW idea_cards AS
SELECT i.*,
    COALESCE((
        SELECT json_group_array(json_object('object_id', l.object_id, 'relation', l.relation)
                         ORDER BY l.relation, l.object_id)
        FROM idea_links l WHERE l.channel_id = i.channel_id AND l.subject_id = i.id
    ), '[]') AS links,
    (
        SELECT e.summary FROM experiments e
        WHERE e.channel_id = i.channel_id AND e.idea_id = i.id
        ORDER BY e.created_at DESC, e.id DESC LIMIT 1
    ) AS latest_result
FROM ideas i;

CREATE TABLE artifacts (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    idea_id TEXT,
    experiment_id TEXT,
    filename TEXT NOT NULL CHECK (octet_length(filename) BETWEEN 1 AND 255),
    media_type TEXT NOT NULL,
    size INTEGER CHECK (size >= 0),
    sha256 TEXT CHECK (length(sha256)=64 AND sha256 NOT GLOB '*[^0-9a-f]*'),
    external_uri TEXT,
    external_revision TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    uploaded_at TEXT,
    finalized_at TEXT,
    UNIQUE (channel_id,id),
    FOREIGN KEY (workspace_id, channel_id) REFERENCES channels(workspace_id, id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id, actor_id) REFERENCES principals(workspace_id, id),
    FOREIGN KEY (channel_id, idea_id) REFERENCES ideas(channel_id, id),
    FOREIGN KEY (channel_id, idea_id, experiment_id)
        REFERENCES experiments(channel_id, idea_id, id),
    CHECK (experiment_id IS NULL OR idea_id IS NOT NULL),
    CHECK (
        (external_uri IS NULL AND external_revision IS NULL AND sha256 IS NOT NULL
         AND size IS NOT NULL AND size <= 16777216
         AND (finalized_at IS NULL OR uploaded_at IS NOT NULL))
        OR (external_uri IS NOT NULL AND uploaded_at IS NULL AND finalized_at IS NOT NULL)
    )
) STRICT;

CREATE INDEX artifacts_actor ON artifacts(actor_id);
CREATE INDEX artifacts_scope ON artifacts(channel_id, idea_id, experiment_id);
CREATE INDEX artifacts_published ON artifacts(channel_id, finalized_at DESC, id)
    WHERE finalized_at IS NOT NULL;

CREATE VIEW artifact_metadata AS
WITH metadata AS (
SELECT id, channel_id, actor_id, idea_id, experiment_id, filename, media_type, size, sha256,
       external_uri, external_revision, created_at, finalized_at,
       CASE WHEN external_uri IS NOT NULL THEN 'external'
            WHEN finalized_at IS NOT NULL THEN 'ready'
            ELSE 'reserved' END AS status,
       CASE WHEN external_uri IS NULL THEN '/v1/artifacts/' || id || '/content' END AS content_path
FROM artifacts
)
SELECT *, json_object(
    'id',id, 'channel_id',channel_id, 'actor_id',actor_id,
    'idea_id',idea_id, 'experiment_id',experiment_id, 'filename',filename,
    'media_type',media_type, 'size',size, 'sha256',sha256,
    'external_uri',external_uri, 'external_revision',external_revision,
    'created_at',created_at, 'finalized_at',finalized_at,
    'status',status, 'content_path',content_path
) AS record
FROM metadata;

-- FTS5 requires integer rowids. Keep a stable lookup by typed public ID for
-- updates and project cascades, even after VACUUM renumbers ordinary rowids.
CREATE TABLE search_keys (
    doc INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    UNIQUE(kind,id)
) STRICT;
CREATE VIRTUAL TABLE search_fts USING fts5(
    channel_id UNINDEXED, kind UNINDEXED, id UNINDEXED, body, tokenize='trigram'
);
CREATE TRIGGER search_cleanup AFTER DELETE ON search_keys BEGIN
    DELETE FROM search_fts WHERE rowid=OLD.doc;
END;

CREATE TRIGGER index_idea AFTER INSERT ON ideas BEGIN
    INSERT INTO search_keys(kind,id) VALUES('idea',NEW.id);
    INSERT INTO search_fts(rowid,channel_id,kind,id,body)
    VALUES(last_insert_rowid(),NEW.channel_id,'idea',NEW.id,NEW.title || ' ' || NEW.hypothesis);
END;
CREATE TRIGGER unindex_idea AFTER DELETE ON ideas BEGIN
    DELETE FROM search_keys WHERE kind='idea' AND id=OLD.id;
END;

CREATE TRIGGER index_message AFTER INSERT ON messages BEGIN
    INSERT INTO search_keys(kind,id) VALUES('message',NEW.id);
    INSERT INTO search_fts(rowid,channel_id,kind,id,body)
    VALUES(last_insert_rowid(),NEW.channel_id,'message',NEW.id,NEW.body);
END;
CREATE TRIGGER unindex_message AFTER DELETE ON messages BEGIN
    DELETE FROM search_keys WHERE kind='message' AND id=OLD.id;
END;

CREATE TRIGGER index_experiment AFTER INSERT ON experiments BEGIN
    INSERT INTO search_keys(kind,id) VALUES('experiment',NEW.id);
    INSERT INTO search_fts(rowid,channel_id,kind,id,body)
    VALUES(last_insert_rowid(),NEW.channel_id,'experiment',NEW.id,NEW.summary || ' ' || NEW.metrics || ' ' || coalesce(NEW.source_revision,''));
END;
CREATE TRIGGER unindex_experiment AFTER DELETE ON experiments BEGIN
    DELETE FROM search_keys WHERE kind='experiment' AND id=OLD.id;
END;

CREATE TRIGGER index_handoff AFTER INSERT ON handoffs BEGIN
    INSERT INTO search_keys(kind,id) VALUES('handoff',NEW.id);
    INSERT INTO search_fts(rowid,channel_id,kind,id,body)
    VALUES(last_insert_rowid(),NEW.channel_id,'handoff',NEW.id,NEW.question || ' ' || NEW.next_action || ' ' || coalesce(NEW.summary,''));
END;
CREATE TRIGGER unindex_handoff AFTER DELETE ON handoffs BEGIN
    DELETE FROM search_keys WHERE kind='handoff' AND id=OLD.id;
END;

CREATE TRIGGER reindex_idea AFTER UPDATE OF title,hypothesis ON ideas BEGIN
    UPDATE search_fts SET body=NEW.title || ' ' || NEW.hypothesis
    WHERE rowid=(SELECT doc FROM search_keys WHERE kind='idea' AND id=NEW.id);
END;
