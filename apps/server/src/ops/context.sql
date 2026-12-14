-- Keep counts exact without sorting the entire transcript. Each section
-- contributes at most offset + page size keys to the final merge.
WITH transfers AS NOT MATERIALIZED (
    SELECT id, created_at FROM handoffs
    WHERE channel_id=$1 AND ($2::text IS NULL OR idea_id=$2) AND 1=ANY($3::int[])
), results AS NOT MATERIALIZED (
    SELECT id, created_at FROM experiments
    WHERE channel_id=$1 AND ($2 IS NULL OR idea_id=$2) AND 2=ANY($3)
), topics AS NOT MATERIALIZED (
    SELECT id, updated_at FROM ideas
    WHERE channel_id=$1 AND ($2 IS NULL OR id=$2) AND 3=ANY($3)
), posts AS NOT MATERIALIZED (
    SELECT id, created_at FROM messages
    WHERE channel_id=$1 AND ($2 IS NULL OR idea_id=$2) AND 4=ANY($3)
), sources(priority, id, stamp) AS (
    SELECT 0, id, NULL::timestamptz FROM channels WHERE id=$1 AND 0=ANY($3)
    UNION ALL
    (SELECT 1, id, created_at FROM transfers ORDER BY created_at DESC,id DESC LIMIT (128 + $4::bigint))
    UNION ALL
    (SELECT 2, id, created_at FROM results ORDER BY created_at DESC,id DESC LIMIT (128 + $4))
    UNION ALL
    (SELECT 3, id, updated_at FROM topics ORDER BY updated_at DESC,id DESC LIMIT (128 + $4))
    UNION ALL
    (SELECT 4, id, created_at FROM posts ORDER BY created_at DESC,id DESC LIMIT (128 + $4))
), page AS (
    SELECT priority, id, stamp FROM sources
    ORDER BY priority, stamp DESC, id DESC LIMIT 128 OFFSET $4
)
SELECT (SELECT cursor FROM channels WHERE id=$1),
       GREATEST(0, (0=ANY($3))::int
            + (SELECT count(*) FROM transfers)
            + (SELECT count(*) FROM results)
            + (SELECT count(*) FROM topics)
            + (SELECT count(*) FROM posts)
            - $4),
       COALESCE(jsonb_agg(CASE p.priority
           WHEN 0 THEN (SELECT jsonb_build_object('section','objectives','id',id,'context',context)
                        FROM channels WHERE id=p.id)
           WHEN 1 THEN (SELECT jsonb_build_object('section','handoffs','id',id,'idea_id',idea_id,
                            'question',question,'next_action',next_action,'source_ids',source_ids,
                            'recipient_id',recipient_id,'revision',revision)
                        FROM handoffs WHERE id=p.id)
           WHEN 2 THEN (SELECT jsonb_build_object('section','results','id',id,'idea_id',idea_id,
                            'outcome',outcome,'summary',summary,'metrics',metrics)
                        FROM experiments WHERE id=p.id)
           WHEN 3 THEN (SELECT jsonb_build_object('section','ideas','id',id,'title',title,
                            'creator_id',creator_id,'reported_subagent',reported_subagent,
                            'status',status,'hypothesis',hypothesis,'revision',revision,'links',links)
                        FROM idea_cards WHERE id=p.id)
           WHEN 4 THEN (SELECT jsonb_build_object('section','messages','id',id,'idea_id',idea_id,
                            'actor_id',actor_id,'reported_subagent',reported_subagent,'body',body)
                        FROM messages WHERE id=p.id)
       END ORDER BY priority, stamp DESC, id DESC), '[]'::jsonb)
FROM page p
