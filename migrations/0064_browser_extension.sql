-- The browser extension signs in with a one-time code that the panel's /connect-browser
-- page hands it, as the apps do through /app-auth.
ALTER TABLE app_auth_codes DROP CONSTRAINT app_auth_codes_purpose_check;
ALTER TABLE app_auth_codes ADD CONSTRAINT app_auth_codes_purpose_check
    CHECK (purpose IN ('signin', 'unlock', 'extension'));
