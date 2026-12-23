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

After your password, Sentinel asks for what you have set up: a code if you
have an authenticator app, your passkey if you have only that. You can always
use a recovery code instead. Each app code works
once: if a sign-in fails right after another, wait for the next code.

If your phone's clock is more than about a minute off, codes will not
match; set the phone to set its time automatically.

## Letting your password manager fill in the code

Your password manager can offer the code the way it offers your password, if
it also holds the authenticator key. 1Password and Bitwarden can do this
(Bitwarden needs a paid plan to make codes).

1. In [Your profile](your-profile.md), choose **Set up** or **Replace** next to
   **Authenticator app**.
2. Under the QR code, choose **Can't scan it?** and copy the key.
3. In your password manager, edit your saved Sentinel login, paste the key
   into its one-time password (or authenticator key) field, and save.
4. Enter the code it now shows, and choose **Confirm**.

At the next sign-in, click the code box and pick the code. In Bitwarden, turn
on **Show autofill suggestions on form fields** under **Settings > Autofill**
first.

If your codes live only in an app on your phone, such as Microsoft
Authenticator or Google Authenticator, the browser cannot see them and has
nothing to offer. A [passkey](passkeys.md) skips the code altogether.

## Recovery codes

If you do not have your phone, enter a recovery code instead of the app
code. Each recovery code works once. To get a fresh set (the old ones stop
working), choose **New codes** in [Your profile](your-profile.md); Sentinel may
ask for a code first.

## New phone

In [Your profile](your-profile.md), choose **Replace** next to
**Authenticator app** and scan the new QR code. The old app keeps working
until you enter a code from the new one.

## Lockout

After **5 wrong codes in a row**, the account is locked for **15 minutes**
(the password step is locked too). Every attempt is in the audit log.

## Confirming it is you

Some actions (new recovery codes, another authenticator app, adding or removing a
passkey; network changes later) ask for a code again if you have not entered one
in the last 5 minutes.

## Lost phone and no recovery codes

An administrator chooses **Edit** next to the person in
**Admin > Users and roles**, then **Lost their second step**. The person
then sets up a new app or passkey at the next sign-in. See
[Users, roles and sites](users-and-roles.md).

If the only administrator lost theirs, someone with access to the database
can run, for the account `jsmith`:

```sql
DELETE FROM mfa_totp WHERE user_id = (SELECT id FROM users WHERE lower(username) = 'jsmith');
DELETE FROM mfa_recovery_codes WHERE user_id = (SELECT id FROM users WHERE lower(username) = 'jsmith');
DELETE FROM passkeys WHERE user_id = (SELECT id FROM users WHERE lower(username) = 'jsmith');
```

The user then sets up a new app or passkey at the next sign-in.
