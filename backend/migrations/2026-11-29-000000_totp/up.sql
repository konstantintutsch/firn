-- Accounts with a password can also ask for a code from an authenticator app
-- when they sign in with it.
ALTER TABLE users
    -- The TOTP secret, encrypted with AES-256-GCM under a key from APP_SECRET.
    ADD COLUMN totp_secret_ciphertext BYTEA,
    ADD COLUMN totp_secret_nonce BYTEA,
    -- Whether signing in needs a code. Until a code from the secret is
    -- confirmed, the secret is only being added to an app.
    ADD COLUMN totp BOOLEAN NOT NULL DEFAULT false,
    -- The last time step whose code was accepted, so that no code works twice.
    ADD COLUMN totp_last_step BIGINT,
    ADD CONSTRAINT users_totp_secret_complete
        CHECK ((totp_secret_ciphertext IS NULL) = (totp_secret_nonce IS NULL)),
    ADD CONSTRAINT users_totp_needs_secret
        CHECK (NOT totp OR totp_secret_ciphertext IS NOT NULL),
    ADD CONSTRAINT users_totp_needs_password
        CHECK (totp_secret_ciphertext IS NULL OR password_hash IS NOT NULL);
