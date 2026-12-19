-- Keep counts exact without sorting the entire transcript. Each section
-- contributes at most offset + page size keys to the final merge.
WITH transfers AS NOT MATERIALIZED (
    SELECT id, created_at FROM handoffs
    WHERE channel_id=?1 AND (?2 IS NULL OR idea_id=?2) AND 1 IN (SELECT value FROM json_each(?3))
), results AS NOT MATERIALIZED (
    SELECT id, created_at FROM experiments
    WHERE channel_id=?1 AND (?2 IS NULL OR idea_id=?2) AND 2 IN (SELECT value FROM json_each(?3))
), topics AS NOT MATERIALIZED (
    SELECT id, updated_at FROM ideas
    WHERE channel_id=?1 AND (?2 IS NULL OR id=?2) AND 3 IN (SELECT value FROM json_each(?3))
), posts AS NOT MATERIALIZED (
    SELECT id, created_at FROM messages
    WHERE channel_id=?1 AND (?2 IS NULL OR idea_id=?2) AND 4 IN (SELECT value FROM json_each(?3))
), sources(priority, id, stamp) AS (
    SELECT 0, id, NULL FROM channels WHERE id=?1 AND 0 IN (SELECT value FROM json_each(?3))
    UNION ALL
    SELECT 1, id, created_at FROM (SELECT * FROM transfers ORDER BY created_at DESC,id DESC LIMIT (128 + ?4))
    UNION ALL
    SELECT 2, id, created_at FROM (SELECT * FROM results ORDER BY created_at DESC,id DESC LIMIT (128 + ?4))
    UNION ALL
    SELECT 3, id, updated_at FROM (SELECT * FROM topics ORDER BY updated_at DESC,id DESC LIMIT (128 + ?4))
    UNION ALL
    SELECT 4, id, created_at FROM (SELECT * FROM posts ORDER BY created_at DESC,id DESC LIMIT (128 + ?4))
), page AS (
    SELECT priority, id, stamp FROM sources
    ORDER BY priority, stamp DESC, id DESC LIMIT 128 OFFSET ?4
)
SELECT (SELECT cursor FROM channels WHERE id=?1),
       max(0, (0 IN (SELECT value FROM json_each(?3)))
            + (SELECT count(*) FROM transfers)
            + (SELECT count(*) FROM results)
            + (SELECT count(*) FROM topics)
            + (SELECT count(*) FROM posts)
            - ?4),
       json_group_array(json(CASE p.priority
           WHEN 0 THEN (SELECT json_object('section','objectives','id',id,'context',context)
                        FROM channels WHERE id=p.id)
           WHEN 1 THEN (SELECT json_object('section','handoffs','id',id,'idea_id',idea_id,
                            'question',question,'next_action',next_action,'source_ids',json(source_ids),'summary',summary,
                            'recipient_id',recipient_id,'revision',revision)
                        FROM handoffs WHERE id=p.id)
           WHEN 2 THEN (SELECT json_object('section','results','id',id,'idea_id',idea_id,
                            'outcome',outcome,'summary',summary,'metrics',json(metrics),'source_revision',source_revision)
                        FROM experiments WHERE id=p.id)
           WHEN 3 THEN (SELECT json_object('section','ideas','id',id,'title',title,
                            'creator_id',creator_id,'reported_subagent',reported_subagent,
                            'status',status,'hypothesis',hypothesis,'revision',revision,'links',json(links))
                        FROM idea_cards WHERE id=p.id)
           WHEN 4 THEN (SELECT json_object('section','messages','id',id,'idea_id',idea_id,
                            'actor_id',actor_id,'reported_subagent',reported_subagent,'body',body)
                        FROM messages WHERE id=p.id)
       END))
FROM page p
