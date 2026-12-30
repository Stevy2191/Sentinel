# Two-step sign-in (authenticator app and recovery codes)

With two-step sign-in, an account signs in with its password and then a
6-digit code from an authenticator app or a passkey (Windows Hello, a phone,
a password manager or a security key; see [Passkeys](passkeys.md)).

It is on for everyone you add. The account made in
[first-run setup](first-run-setup.md) starts without it: its password is
enough.

## Turning it on or off for someone

An administrator chooses **Edit** next to the person in
**Admin > Users and roles** and ticks or clears **Ask for a second step**. It
counts from their next sign-in.

- **Off:** the password alone signs them in. An app or passkey they have stays,
  but Sentinel does not ask for it; **Sign in with a passkey** still works.
- **On:** if they have no app or passkey yet, Sentinel helps them set one up at
  the next sign-in.

Someone without it turns it on for themselves by setting up an app or a
passkey in [Your profile](your-profile.md).

Anyone who learns the password of an account without a second step has the
account. Keep it on for administrators that people use every day, above all
if Sentinel can be reached from the internet.

People from [Active Directory](active-directory.md) or who
[sign in with Microsoft](sign-in-with-microsoft.md#second-step) do not have this
switch: a Windows password always needs a second step in Sentinel.

## Setting up your authenticator app

If your account needs a second step, Sentinel asks you to set up an app (or a
passkey instead) the first time you sign in:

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
working), choose **New codes** in [Your profile](your-profile.md).

## New phone

In [Your profile](your-profile.md), choose **Replace** next to
**Authenticator app** and scan the new QR code. The old app keeps working
until you enter a code from the new one.

## Lockout

After **5 wrong codes in a row**, the account is locked for **15 minutes**
(the password step is locked too). Every attempt is in the audit log.

## Asked once

Sentinel asks for the second step when you sign in, and not again until you
sign in the next time, whatever you change. The [audit log](audit-log.md) has
every change with the name of who made it.

So lock your screen when you leave it, or sign out. How long Sentinel keeps
someone signed in who does nothing is in **Admin > Authentication**.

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
