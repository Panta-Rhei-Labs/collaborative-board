-- Existing bearer credentials remain valid in standalone installations.
-- A claimed invitation cannot be presented again as a bearer credential.
ALTER TABLE board.principals
    ADD COLUMN supabase_user_id uuid UNIQUE,
    ALTER COLUMN token_hash DROP NOT NULL,
    ADD CONSTRAINT principal_credential CHECK (
        (supabase_user_id IS NULL AND token_hash IS NOT NULL)
        OR (supabase_user_id IS NOT NULL AND token_hash IS NULL AND role <> 'agent')
    );
