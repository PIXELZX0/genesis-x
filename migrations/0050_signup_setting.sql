-- Who may create an account (Admin › Settings › Sign-up). NULL follows GX_ALLOW_SIGNUP;
-- false leaves sign-up to people with an invitation link (and the very first account).
ALTER TABLE system_settings
    ADD COLUMN allow_signup      BOOLEAN,
    ADD COLUMN signup_updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    ADD COLUMN signup_updated_at TIMESTAMPTZ;
