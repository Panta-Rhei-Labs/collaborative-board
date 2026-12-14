-- Labels are optional agent claims, never principals. Handoffs change owner_id.
ALTER TABLE board.events ADD COLUMN reported_subagent text;
ALTER TABLE board.messages ADD COLUMN reported_subagent text;
ALTER TABLE board.ideas
    ADD COLUMN reported_subagent text,
    ADD COLUMN creator_id text REFERENCES board.principals(id);
CREATE INDEX ideas_creator ON board.ideas(creator_id) WHERE creator_id IS NOT NULL;

-- Append fields after the existing view columns for rolling upgrades.
CREATE OR REPLACE VIEW board.idea_cards WITH (security_invoker = true) AS
SELECT i.id, i.channel_id, i.owner_id, i.title, i.hypothesis, i.status, i.revision,
    i.created_at, i.updated_at,
    COALESCE((
        SELECT jsonb_agg(jsonb_build_object('object_id', l.object_id, 'relation', l.relation)
                         ORDER BY l.relation, l.object_id)
        FROM board.idea_links l WHERE l.channel_id = i.channel_id AND l.subject_id = i.id
    ), '[]'::jsonb) AS links,
    (
        SELECT e.summary FROM board.experiments e
        WHERE e.channel_id = i.channel_id AND e.idea_id = i.id
        ORDER BY e.created_at DESC, e.id DESC LIMIT 1
    ) AS latest_result,
    i.creator_id, i.reported_subagent
FROM board.ideas i;
