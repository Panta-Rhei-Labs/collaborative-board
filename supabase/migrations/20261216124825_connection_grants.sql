-- One agent principal represents one authenticated connection. Its token, sponsor,
-- revocation state and evidence IDs survive the move to project grants.
CREATE TABLE board.agent_grants (
    workspace_id text NOT NULL,
    agent_id text NOT NULL,
    channel_id text NOT NULL,
    permission text NOT NULL CHECK (permission IN ('read_only','contributor','researcher')),
    alias text CHECK (length(alias) BETWEEN 1 AND 100 AND alias = btrim(alias)),
    PRIMARY KEY (agent_id,channel_id),
    FOREIGN KEY (workspace_id,agent_id) REFERENCES board.principals(workspace_id,id) ON DELETE CASCADE,
    FOREIGN KEY (workspace_id,channel_id) REFERENCES board.channels(workspace_id,id) ON DELETE CASCADE
);
CREATE INDEX agent_grants_project ON board.agent_grants(channel_id,agent_id);

INSERT INTO board.agent_grants(workspace_id,agent_id,channel_id,permission)
SELECT workspace_id,id,channel_id,permission FROM board.principals WHERE role='agent';

ALTER TABLE board.principals DROP CONSTRAINT principal_agent_grant,
    DROP CONSTRAINT principal_sponsor, DROP COLUMN permission;
UPDATE board.principals SET channel_id=NULL WHERE role='agent';
-- A standalone project-only sponsor disappears with their sole project.
ALTER TABLE board.principals
    ADD CONSTRAINT principal_sponsor FOREIGN KEY (workspace_id,sponsor_id)
        REFERENCES board.principals(workspace_id,id) ON DELETE CASCADE,
    ADD CONSTRAINT principal_agent_connection CHECK (
        (role='agent' AND channel_id IS NULL AND sponsor_id IS NOT NULL AND sponsor_id <> id)
        OR (role<>'agent' AND sponsor_id IS NULL AND last_seen_at IS NULL)
    );

ALTER TABLE board.events ADD COLUMN project_alias text;
