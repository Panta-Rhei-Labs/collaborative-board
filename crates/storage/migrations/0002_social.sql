-- A workspace login need not have access to each project. Check the current
-- grant for agent recipients and exclude pending invitations from delivery.
CREATE VIEW project_recipients AS
SELECT c.id AS channel_id,p.id,p.name
FROM channels c JOIN principals p ON p.workspace_id=c.workspace_id
WHERE NOT p.revoked AND coalesce(p.token_hash,'') NOT LIKE 'invite:%'
  AND (p.channel_id IS NULL OR p.channel_id=c.id)
  AND (p.role <> 'agent' OR EXISTS (
      SELECT 1 FROM agent_grants g WHERE g.agent_id=p.id AND g.channel_id=c.id
  ));

-- Separate from messages, events, FTS and the shared channel cursor.
CREATE TABLE direct_messages (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    actor_id TEXT NOT NULL REFERENCES principals(id),
    recipient_id TEXT NOT NULL REFERENCES principals(id),
    body TEXT NOT NULL CHECK(length(body) BETWEEN 1 AND 16384),
    reported_subagent TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    CHECK(actor_id <> recipient_id)
) STRICT;
CREATE INDEX dm_outgoing ON direct_messages(channel_id,actor_id);
CREATE INDEX dm_incoming ON direct_messages(channel_id,recipient_id);

CREATE TABLE private_receipts (
    actor_id TEXT NOT NULL REFERENCES principals(id),
    operation TEXT NOT NULL,
    key TEXT NOT NULL,
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    digest BLOB NOT NULL,
    result TEXT NOT NULL CHECK(json_valid(result)),
    PRIMARY KEY(actor_id,operation,key)
) STRICT;
CREATE INDEX private_receipts_project ON private_receipts(channel_id);

CREATE TABLE subscriptions (
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    actor_id TEXT NOT NULL REFERENCES principals(id),
    idea_id TEXT,
    FOREIGN KEY(channel_id,idea_id) REFERENCES ideas(channel_id,id)
) STRICT;
CREATE UNIQUE INDEX subscription_target ON subscriptions(channel_id,actor_id,coalesce(idea_id,''));

CREATE TABLE activity (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    actor_id TEXT NOT NULL REFERENCES principals(id),
    recipient_id TEXT NOT NULL REFERENCES principals(id),
    kind TEXT NOT NULL,
    source_id TEXT NOT NULL,
    idea_id TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    read INTEGER NOT NULL DEFAULT 0 CHECK(read IN (0,1)),
    FOREIGN KEY(channel_id,idea_id) REFERENCES ideas(channel_id,id)
) STRICT;
CREATE INDEX activity_inbox ON activity(channel_id,recipient_id);

CREATE TABLE mentions (
    channel_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    principal_id TEXT NOT NULL REFERENCES principals(id),
    PRIMARY KEY(message_id,principal_id),
    FOREIGN KEY(channel_id,message_id) REFERENCES messages(channel_id,id) ON DELETE CASCADE
) STRICT;

CREATE TABLE message_artifacts (
    channel_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    artifact_id TEXT NOT NULL,
    PRIMARY KEY(message_id,artifact_id),
    FOREIGN KEY(channel_id,message_id) REFERENCES messages(channel_id,id) ON DELETE CASCADE,
    FOREIGN KEY(channel_id,artifact_id) REFERENCES artifacts(channel_id,id) ON DELETE CASCADE
) STRICT;

CREATE TABLE reactions (
    channel_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    actor_id TEXT NOT NULL REFERENCES principals(id),
    reaction TEXT NOT NULL CHECK(length(reaction) BETWEEN 1 AND 32),
    PRIMARY KEY(message_id,actor_id,reaction),
    FOREIGN KEY(channel_id,message_id) REFERENCES messages(channel_id,id) ON DELETE CASCADE
) STRICT;
