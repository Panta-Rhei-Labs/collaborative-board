-- Delete the project as one statement. Nested composite FKs still check scope.
ALTER TABLE board.events DROP CONSTRAINT events_channel_id_fkey,
    ADD FOREIGN KEY (channel_id) REFERENCES board.channels(id) ON DELETE CASCADE;
ALTER TABLE board.receipts ADD FOREIGN KEY (channel_id) REFERENCES board.channels(id) ON DELETE CASCADE;
CREATE INDEX receipts_project ON board.receipts(channel_id);
ALTER TABLE board.ideas DROP CONSTRAINT ideas_channel_id_fkey,
    ADD FOREIGN KEY (channel_id) REFERENCES board.channels(id) ON DELETE CASCADE;
ALTER TABLE board.messages DROP CONSTRAINT messages_channel_id_fkey,
    ADD FOREIGN KEY (channel_id) REFERENCES board.channels(id) ON DELETE CASCADE;
ALTER TABLE board.idea_links ADD FOREIGN KEY (channel_id) REFERENCES board.channels(id) ON DELETE CASCADE;
ALTER TABLE board.experiments ADD FOREIGN KEY (channel_id) REFERENCES board.channels(id) ON DELETE CASCADE;
ALTER TABLE board.handoffs ADD FOREIGN KEY (channel_id) REFERENCES board.channels(id) ON DELETE CASCADE;
ALTER TABLE board.artifacts DROP CONSTRAINT artifacts_workspace_id_channel_id_fkey,
    ADD FOREIGN KEY (workspace_id,channel_id) REFERENCES board.channels(workspace_id,id) ON DELETE CASCADE;
ALTER TABLE board.principals DROP CONSTRAINT principals_workspace_id_channel_id_fkey,
    ADD FOREIGN KEY (workspace_id,channel_id) REFERENCES board.channels(workspace_id,id) ON DELETE CASCADE;
CREATE INDEX principals_project ON board.principals(channel_id) WHERE channel_id IS NOT NULL;

-- No names, file contents, user data or external URLs survive in the cleanup queue.
CREATE TABLE board.pending_object_deletions (
    workspace_id text NOT NULL,
    channel_id text NOT NULL,
    artifact_id text PRIMARY KEY
);
