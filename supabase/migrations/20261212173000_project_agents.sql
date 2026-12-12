ALTER TABLE board.principals
    ADD COLUMN sponsor_id text,
    ADD COLUMN permission text,
    ADD COLUMN last_seen_at timestamptz;

-- Preserve existing agent IDs, credentials, scopes and access on upgrade.
UPDATE board.principals AS agent
SET sponsor_id = (
        SELECT min(owner.id) FROM board.principals AS owner
        WHERE owner.workspace_id = agent.workspace_id
          AND owner.role = 'owner' AND NOT owner.revoked
    ),
    permission = 'researcher'
WHERE agent.role = 'agent';

ALTER TABLE board.principals
    ADD CONSTRAINT principal_sponsor FOREIGN KEY (workspace_id, sponsor_id)
        REFERENCES board.principals (workspace_id, id),
    ADD CONSTRAINT principal_agent_grant CHECK (
        (role = 'agent' AND channel_id IS NOT NULL
            AND sponsor_id IS NOT NULL AND sponsor_id <> id
            AND permission IS NOT NULL
            AND permission IN ('read_only', 'contributor', 'researcher'))
        OR (role <> 'agent' AND sponsor_id IS NULL
            AND permission IS NULL AND last_seen_at IS NULL)
    );

CREATE INDEX principals_sponsor ON board.principals (workspace_id, sponsor_id)
    WHERE sponsor_id IS NOT NULL;
