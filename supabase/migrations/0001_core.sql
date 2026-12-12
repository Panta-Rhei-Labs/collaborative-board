REVOKE ALL ON SCHEMA board FROM PUBLIC;
CREATE TABLE workspaces (
    id text PRIMARY KEY,
    name text NOT NULL
);
CREATE TABLE channels (
    id text PRIMARY KEY,
    workspace_id text NOT NULL REFERENCES workspaces(id),
    name text NOT NULL,
    context text NOT NULL DEFAULT '',
    cursor bigint NOT NULL DEFAULT 0 CHECK (cursor >= 0),
    UNIQUE(workspace_id, name),
    UNIQUE(workspace_id, id)
);
CREATE TABLE principals (
    id text PRIMARY KEY,
    workspace_id text NOT NULL REFERENCES workspaces(id),
    name text NOT NULL,
    role text NOT NULL CHECK (role IN ('owner','member','agent')),
    channel_id text,
    token_hash text NOT NULL UNIQUE,
    revoked boolean NOT NULL DEFAULT false,
    UNIQUE(workspace_id, id),
    FOREIGN KEY (workspace_id,channel_id) REFERENCES channels(workspace_id,id)
);
CREATE UNIQUE INDEX active_member_names ON principals (workspace_id,lower(name)) WHERE NOT revoked;
CREATE TABLE events (
    channel_id text NOT NULL REFERENCES channels(id),
    cursor bigint NOT NULL,
    actor_id text NOT NULL REFERENCES principals(id),
    operation text NOT NULL,
    result jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY(channel_id,cursor)
);
CREATE TABLE receipts (
    actor_id text NOT NULL REFERENCES principals(id),
    operation text NOT NULL,
    key text NOT NULL,
    channel_id text NOT NULL,
    cursor bigint NOT NULL,
    digest bytea NOT NULL,
    PRIMARY KEY(actor_id,operation,key),
    FOREIGN KEY(channel_id,cursor) REFERENCES events(channel_id,cursor)
);
