-- The token in the old cookie was sent with every request. Sessions now start
-- with a refresh token in another cookie, so the old ones cannot be used.
DELETE FROM sessions;

-- Named in the access tokens of the session, so that the session can be told
-- apart without its refresh token.
ALTER TABLE sessions ADD COLUMN id UUID NOT NULL UNIQUE DEFAULT gen_random_uuid();
