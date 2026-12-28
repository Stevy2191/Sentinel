-- Whether an account needs a second step (authenticator app or passkey)
-- after its password. On for everyone who is here; an administrator turns it
-- off per person, and first-run setup makes the first administrator without.
ALTER TABLE users ADD COLUMN second_step_required boolean NOT NULL DEFAULT true;
