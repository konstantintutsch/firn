-- Accounts can sign in with a username and password, besides or instead of
-- OpenID Connect.
ALTER TABLE users
    ALTER COLUMN oidc_issuer DROP NOT NULL,
    ALTER COLUMN oidc_subject DROP NOT NULL,
    -- Always lowercase, so that names that only differ in case cannot both exist.
    ADD COLUMN username TEXT UNIQUE CHECK (username = lower(username)),
    -- An Argon2id hash in the PHC string format, with its salt and parameters.
    ADD COLUMN password_hash TEXT,
    ADD CONSTRAINT users_password_needs_username
        CHECK (password_hash IS NULL OR username IS NOT NULL),
    ADD CONSTRAINT users_oidc_identity_complete
        CHECK ((oidc_issuer IS NULL) = (oidc_subject IS NULL)),
    ADD CONSTRAINT users_can_sign_in
        CHECK (oidc_subject IS NOT NULL OR password_hash IS NOT NULL);
