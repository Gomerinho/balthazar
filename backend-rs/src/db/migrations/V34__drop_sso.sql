-- Sign-in through an identity provider is gone: a member signs in with a password.
--
-- No session a provider opened may outlive it. The remembered ones say so. The others are only a
-- token in a browser, even after the identity was unlinked, so where a provider was ever used every
-- token is refused; a device remembered after a password sign-in gets new ones by itself.
--
-- An account that never had a password needs a reset link from an administrator, or
-- ADMIN_RECOVERY_ENABLED for the administrator itself.
UPDATE app_user SET token_version = token_version + 1
WHERE EXISTS (SELECT 1 FROM user_identity)
   OR EXISTS (SELECT 1 FROM setup_audit WHERE event LIKE 'sso.%');
DELETE FROM persistent_session WHERE sso_authenticated_at IS NOT NULL;

ALTER TABLE persistent_session DROP COLUMN sso_authenticated_at;
DROP TABLE user_identity;
