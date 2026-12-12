-- The server owns this private schema. Thread IDs and graph node IDs are idea IDs.
CREATE TABLE ideas (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    channel_id text NOT NULL REFERENCES channels (id),
    owner_id text NOT NULL REFERENCES principals (id),
    title text NOT NULL CHECK (octet_length(title) BETWEEN 1 AND 240),
    hypothesis text NOT NULL CHECK (octet_length(hypothesis) BETWEEN 1 AND 8192),
    status text NOT NULL DEFAULT 'proposed'
        CHECK (status IN ('proposed', 'in_progress', 'validated', 'rejected', 'inconclusive')),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (channel_id, id)
);
CREATE INDEX ideas_feed ON ideas (channel_id, created_at DESC, id DESC);
CREATE INDEX ideas_owner ON ideas (owner_id, channel_id);
CREATE INDEX ideas_updated ON ideas (channel_id, updated_at DESC, id DESC);

CREATE TABLE idea_links (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    channel_id text NOT NULL,
    subject_id text NOT NULL,
    object_id text NOT NULL,
    actor_id text NOT NULL REFERENCES principals (id),
    relation text NOT NULL CHECK (relation IN
        ('derived_from', 'inspired_by', 'combines', 'contradicts', 'replicates', 'related_to')),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (subject_id <> object_id),
    FOREIGN KEY (channel_id, subject_id) REFERENCES ideas (channel_id, id),
    FOREIGN KEY (channel_id, object_id) REFERENCES ideas (channel_id, id),
    UNIQUE (channel_id, subject_id, relation, object_id)
);
CREATE INDEX idea_links_parent ON idea_links (channel_id, object_id);
CREATE INDEX idea_links_actor ON idea_links (actor_id);

CREATE TABLE messages (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    channel_id text NOT NULL REFERENCES channels (id),
    idea_id text,
    actor_id text NOT NULL REFERENCES principals (id),
    body text NOT NULL CHECK (octet_length(body) BETWEEN 1 AND 16384),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (channel_id, idea_id) REFERENCES ideas (channel_id, id)
);
CREATE INDEX messages_thread ON messages (channel_id, idea_id, created_at DESC, id DESC);
CREATE INDEX messages_recent ON messages (channel_id, created_at DESC, id DESC);
CREATE INDEX messages_actor ON messages (actor_id);

CREATE TABLE experiments (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    channel_id text NOT NULL,
    idea_id text NOT NULL,
    actor_id text NOT NULL REFERENCES principals (id),
    outcome text NOT NULL CHECK (outcome IN ('completed', 'failed')),
    summary text NOT NULL CHECK (octet_length(summary) BETWEEN 1 AND 8192),
    metrics jsonb NOT NULL CHECK (jsonb_typeof(metrics) = 'array'),
    source_revision text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (channel_id, idea_id) REFERENCES ideas (channel_id, id),
    UNIQUE (channel_id, id),
    UNIQUE (channel_id, idea_id, id)
);
CREATE INDEX experiments_thread ON experiments (channel_id, idea_id, created_at DESC, id DESC);
CREATE INDEX experiments_recent ON experiments (channel_id, created_at DESC, id DESC);
CREATE INDEX experiments_actor ON experiments (actor_id);

CREATE TABLE handoffs (
    id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
    channel_id text NOT NULL,
    idea_id text NOT NULL,
    revision bigint NOT NULL,
    actor_id text NOT NULL REFERENCES principals (id),
    recipient_id text NOT NULL REFERENCES principals (id),
    question text NOT NULL CHECK (octet_length(question) BETWEEN 1 AND 2048),
    next_action text NOT NULL CHECK (octet_length(next_action) BETWEEN 1 AND 2048),
    source_ids text[] NOT NULL CHECK (cardinality(source_ids) BETWEEN 1 AND 32),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (channel_id, idea_id) REFERENCES ideas (channel_id, id)
);
CREATE INDEX handoffs_thread ON handoffs (channel_id, idea_id, created_at DESC, id DESC);
CREATE INDEX handoffs_recent ON handoffs (channel_id, created_at DESC, id DESC);
CREATE INDEX handoffs_recipient ON handoffs (recipient_id);
CREATE INDEX handoffs_actor ON handoffs (actor_id);

CREATE VIEW idea_cards WITH (security_invoker = true) AS
SELECT i.*,
    COALESCE((
        SELECT jsonb_agg(jsonb_build_object('object_id', l.object_id, 'relation', l.relation)
                         ORDER BY l.relation, l.object_id)
        FROM idea_links l WHERE l.channel_id = i.channel_id AND l.subject_id = i.id
    ), '[]'::jsonb) AS links,
    (
        SELECT e.summary FROM experiments e
        WHERE e.channel_id = i.channel_id AND e.idea_id = i.id
        ORDER BY e.created_at DESC, e.id DESC LIMIT 1
    ) AS latest_result
FROM ideas i;
