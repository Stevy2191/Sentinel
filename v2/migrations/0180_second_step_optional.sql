-- Whether an account needs a second step (authenticator app or passkey)
-- after its password. On for everyone who is here; an administrator turns it
-- off per person, and first-run setup makes the first administrator without.
ALTER TABLE users ADD COLUMN second_step_required boolean NOT NULL DEFAULT true;

-- A first administrator who has not set one up yet does without as well: so
-- far their password was enough to set one up and get in.
UPDATE users SET second_step_required = false
WHERE id = (SELECT admin_user_id FROM first_run)
  AND source = 'local'
  AND NOT EXISTS (SELECT 1 FROM mfa_totp t WHERE t.user_id = users.id AND t.confirmed_at IS NOT NULL)
  AND NOT EXISTS (SELECT 1 FROM passkeys p WHERE p.user_id = users.id);
