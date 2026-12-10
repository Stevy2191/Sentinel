# Two-step sign-in (authenticator app and recovery codes)

Every account signs in with two steps: the password, then a 6-digit code
from an authenticator app or a passkey (Windows Hello, a phone, a password
manager or a security key; see [Passkeys](passkeys.md)). This is always
on; it cannot be turned off.

## Setting up your authenticator app

The first time you sign in, Sentinel asks you to set up an app (or a
passkey instead):

1. Install any authenticator app (for example Microsoft Authenticator,
   Google Authenticator, 1Password, Bitwarden, or Aegis).
2. Scan the QR code Sentinel shows, or type in the key shown under it.
3. Enter the 6-digit code the app shows.
4. **Save your 10 recovery codes** somewhere safe (a password manager, or
   printed and locked away). Sentinel shows them only this once.

## Signing in

After your password, enter the current code from the app. Each code works
once: if a sign-in fails right after another, wait for the next code.

If your phone's clock is more than about a minute off, codes will not
match; set the phone to set its time automatically.

## Recovery codes

If you do not have your phone, enter a recovery code instead of the app
code. Each recovery code works once. To get a fresh set (the old ones stop
working), use **Profile > Two-step sign-in > New recovery codes**; Sentinel
asks for a code first.

## Lockout

After **5 wrong codes in a row**, the account is locked for **15 minutes**
(the password step is locked too). Every attempt is in the audit log.

## Confirming it is you

Some actions (making new recovery codes now; network changes and other
sensitive actions later) ask for a code again if you have not entered one
in the last 5 minutes.

## Lost phone and no recovery codes

An administrator must reset the account's authenticator. Until the user
management page has a button for it, an administrator with database access
can run, for the account `jsmith`:

```sql
DELETE FROM mfa_totp WHERE user_id = (SELECT id FROM users WHERE lower(username) = 'jsmith');
DELETE FROM mfa_recovery_codes WHERE user_id = (SELECT id FROM users WHERE lower(username) = 'jsmith');
DELETE FROM passkeys WHERE user_id = (SELECT id FROM users WHERE lower(username) = 'jsmith');
```

The user then sets up a new app or passkey at the next sign-in.
