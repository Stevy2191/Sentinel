# Signing in and staying signed in

## Signing in

Sign in with your user name (capitals do not matter) and password. If the
password is wrong, or the account is locked after 10 wrong passwords,
Sentinel says only that the sign-in failed, so nobody can find out which
accounts exist. A lockout lasts 15 minutes. See
[Local accounts and passwords](local-accounts.md).

After 30 failed sign-ins from one address within 10 minutes, whichever
accounts they were for, Sentinel refuses more from that address for a few
minutes and says how long to wait. People who are already signed in are not
affected. If this happens to everyone at once behind a reverse proxy, the
proxy is probably missing from `SENTINEL_TRUSTED_PROXIES`, so all sign-ins
seem to come from it; see [Running behind a reverse proxy](reverse-proxy.md).

If your account needs a second step, Sentinel asks for it after the password: a code
from your authenticator app, or a passkey (**Use a passkey**). A recovery
code (**Use a recovery code**) works too. You have 10 minutes; after that, start with the
password again. The first time, Sentinel helps you set a second step up.
See [Two-step sign-in](two-step-sign-in.md).

**Sign in with a passkey** skips the password altogether; see
[Passkeys](passkeys.md). The passkey buttons show only over HTTPS.

If your administrator set up [Active Directory](active-directory.md), use your
Windows user name and password in the same boxes.

**Sign in with Microsoft** is there when an administrator set it up; see
[Sign in with Microsoft](sign-in-with-microsoft.md).

Afterwards you land on the page you asked for, or on the start page you
picked in [Your profile](your-profile.md).

The orbs behind the sign-in box do not move? See
[Troubleshooting](troubleshooting.md#the-background-of-the-sign-in-page-is-not-moving).

## How long you stay signed in

- **Sliding 30 days.** Each time you use Sentinel, your sign-in on that
  browser is extended to 30 days from now. A Microsoft sign-in lasts 12
  hours and is not extended.
- **Idle timeout.** If you do not use Sentinel for a while, you are signed
  out. The default is 8 hours; an admin sets it with **Session idle
  timeout** (`security.session_idle_minutes`, 0 turns it off). See
  [Server configuration](configuration.md).

You are also signed out everywhere, at once, when:

- your password is changed (by you or an admin), except in the browser
  where you changed it yourself;
- an admin disables or deletes your account, or changes your role;
- you choose **Sign out others** in [Your profile](your-profile.md), for
  example after losing a laptop. This browser stays signed in.

## Choosing a new password

After an admin resets your password, Sentinel asks you to choose a new one
before anything else.

Forgot it? Choose **Forgot your password?** on the sign-in page to get a
reset link by email. See
[Invitations and password reset](invitations-and-password-reset.md).

## Cookies and HTTPS

Sentinel keeps your sign-in in one cookie that scripts on the page cannot
read and that other sites cannot use. Over HTTPS the cookie is marked
secure, so browsers send it only over HTTPS. Over plain HTTP (a homelab
without a certificate) it still works, but anyone on the network path
could copy it: use HTTPS for anything beyond a test install (see
[Running behind a reverse proxy](reverse-proxy.md)).
