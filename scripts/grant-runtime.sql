-- Run as the dedicated instance owner after migrations, before serving requests.
\getenv app_password BOARD_APP_PASSWORD
BEGIN;
SELECT 'CREATE ROLE board_app LOGIN'
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'board_app')
\gexec
ALTER ROLE board_app PASSWORD :'app_password';
GRANT USAGE ON SCHEMA board TO board_app;
SELECT format('GRANT SELECT, INSERT%s ON TABLE board.%I TO board_app',
              CASE WHEN tablename IN ('channels', 'principals', 'ideas', 'artifacts', 'agent_grants')
                   THEN ', UPDATE' ELSE '' END, tablename)
FROM pg_tables
WHERE schemaname = 'board' AND tablename <> '_sqlx_migrations'
\gexec
GRANT DELETE ON board.agent_grants, board.channels, board.pending_object_deletions TO board_app;
GRANT SELECT ON board.idea_cards, board.artifact_metadata TO board_app;
COMMIT;
