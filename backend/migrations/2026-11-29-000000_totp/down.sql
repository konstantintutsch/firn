ALTER TABLE users
    DROP CONSTRAINT users_totp_needs_password,
    DROP CONSTRAINT users_totp_needs_secret,
    DROP CONSTRAINT users_totp_secret_complete,
    DROP COLUMN totp_last_step,
    DROP COLUMN totp,
    DROP COLUMN totp_secret_nonce,
    DROP COLUMN totp_secret_ciphertext;
