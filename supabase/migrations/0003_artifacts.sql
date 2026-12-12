CREATE TABLE artifacts (
    id text PRIMARY KEY,
    workspace_id text NOT NULL,
    channel_id text NOT NULL,
    actor_id text NOT NULL,
    idea_id text,
    experiment_id text,
    filename text NOT NULL CHECK (octet_length(filename) BETWEEN 1 AND 255),
    media_type text NOT NULL,
    size bigint CHECK (size >= 0),
    sha256 text CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    external_uri text,
    external_revision text,
    created_at timestamptz NOT NULL DEFAULT now(),
    uploaded_at timestamptz,
    finalized_at timestamptz,
    FOREIGN KEY (workspace_id, channel_id) REFERENCES channels(workspace_id, id),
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
);

CREATE INDEX artifacts_actor ON artifacts(actor_id);
CREATE INDEX artifacts_scope ON artifacts(channel_id, idea_id, experiment_id);
CREATE INDEX artifacts_published ON artifacts(channel_id, finalized_at DESC, id)
    WHERE finalized_at IS NOT NULL;

CREATE VIEW artifact_metadata WITH (security_invoker = true) AS
SELECT id, channel_id, actor_id, idea_id, experiment_id, filename, media_type, size, sha256,
       external_uri, external_revision, created_at, finalized_at,
       CASE WHEN external_uri IS NOT NULL THEN 'external'
            WHEN finalized_at IS NOT NULL THEN 'ready'
            ELSE 'reserved' END AS status,
       CASE WHEN external_uri IS NULL THEN '/v1/artifacts/' || id || '/content' END AS content_path
FROM artifacts;
