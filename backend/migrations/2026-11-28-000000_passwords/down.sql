-- Accounts without an OpenID Connect identity cannot exist before this
-- migration, so they are deleted with all their data.
DELETE FROM users WHERE oidc_subject IS NULL;
ALTER TABLE users
    DROP CONSTRAINT users_can_sign_in,
    DROP CONSTRAINT users_oidc_identity_complete,
    DROP CONSTRAINT users_password_needs_username,
    DROP COLUMN password_hash,
    DROP COLUMN username,
    ALTER COLUMN oidc_issuer SET NOT NULL,
    ALTER COLUMN oidc_subject SET NOT NULL;
