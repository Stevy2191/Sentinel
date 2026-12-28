# Invitations and password reset

Sentinel can email two kinds of links: an **invitation** to a new user,
and a **password reset** link to someone who forgot their password. Both
work once and expire.

## What needs to be set up

An administrator sets, in the settings (or the environment, see
[Server configuration](configuration.md)):

- **External URL** (`general.external_url`): the address people use, such
  as `https://monitor.example.org`. Links in emails point there. Without
  it, Sentinel sends no links.
- **Mail server** (`smtp.host`, `smtp.port`, `smtp.security`) and the
  **sender** (`smtp.from`), plus `smtp.username` and `smtp.password` if
  the server needs a sign-in. `smtp.security` is `starttls` for port 587
  (the default), `tls` for port 465, or `none` only for a relay on your
  own network.

## Inviting someone

Someone with the **Manage users** permission enters the new user's user
name, name and email address, and picks their role and sites (see
[Users, roles and sites](users-and-roles.md)). Sentinel emails a link
that works for **7 days**. If the email cannot be sent, nothing is created;
fix the mail settings and try again. Inviting the same address again
replaces the earlier link, and an invitation can be revoked before it is
used.

The person opens the link, chooses a password (see
[Local accounts and passwords](local-accounts.md) for the rules) and then
signs in. At the first sign-in they set up two-step sign-in. A link
creates one account, even if it is opened twice.

## Forgot your password?

On the sign-in page, choose **Forgot your password?** and enter your user
name or email address. If it is a Sentinel account with an email address,
a link arrives that works for **60 minutes**. Sentinel shows the same
message whether or not the account exists, so the page cannot be used to
find out who has an account.

- Choosing a new password signs you out everywhere.
- If your account has a second step, you still need it (authenticator app, passkey or recovery
  code) to sign in. If you lost that too, ask an administrator (see
  [Two-step sign-in](two-step-sign-in.md)).
- At most 3 links per account per hour; asking again makes the earlier
  link stop working.
- Accounts that sign in through Active Directory or Microsoft change their
  password there, not in Sentinel. Disabled accounts get no link.

- *"This Sentinel cannot send email yet"*: no mail server is set up (see
  above). An administrator has to help you.

If you did not ask for a reset email, ignore it: nothing changes until
someone opens the link and chooses a password. Every request is in the
audit log.
