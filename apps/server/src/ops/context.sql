WITH sources(priority, id, stamp) AS (
    SELECT 0, id, NULL::timestamptz FROM channels WHERE id=$1 AND 0=ANY($3::int[])
    UNION ALL
    SELECT 1, id, created_at FROM handoffs
    WHERE channel_id=$1 AND ($2::text IS NULL OR idea_id=$2) AND 1=ANY($3)
    UNION ALL
    SELECT 2, id, created_at FROM experiments
    WHERE channel_id=$1 AND ($2::text IS NULL OR idea_id=$2) AND 2=ANY($3)
    UNION ALL
    SELECT 3, id, updated_at FROM ideas
    WHERE channel_id=$1 AND ($2::text IS NULL OR id=$2) AND 3=ANY($3)
    UNION ALL
    SELECT 4, id, created_at FROM messages
    WHERE channel_id=$1 AND ($2::text IS NULL OR idea_id=$2) AND 4=ANY($3)
), page AS (
    SELECT priority, id, stamp, COUNT(*) OVER () AS total FROM sources
    ORDER BY priority, stamp DESC, id DESC LIMIT 128 OFFSET $4
)
SELECT (SELECT cursor FROM channels WHERE id=$1),
       GREATEST(0,MAX(total)-$4::bigint),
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
                            'status',status,'hypothesis',hypothesis,'revision',revision,'links',links)
                        FROM idea_cards WHERE id=p.id)
           WHEN 4 THEN (SELECT jsonb_build_object('section','messages','id',id,'idea_id',idea_id,
                            'actor_id',actor_id,'body',body)
                        FROM messages WHERE id=p.id)
       END ORDER BY priority, stamp DESC, id DESC), '[]'::jsonb)
FROM page p
