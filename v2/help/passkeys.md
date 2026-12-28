# Passkeys

A passkey lets you sign in with your device instead of typing codes:
Windows Hello, Touch ID or Face ID, your phone, a password manager
(1Password, Bitwarden and others), or a security key. You never need to
buy a hardware key.

A passkey can be your second sign-in step (after your password), or you
can sign in with the passkey alone and skip the password.

## Before you start

Passkeys work only when Sentinel is reached by a **name over HTTPS**, such
as `https://monitor.example.org` (or `http://localhost` when testing). They
do not work at an IP address or over plain HTTP. Behind a reverse proxy,
see [Reverse proxy](reverse-proxy.md); set **Configure > Settings >
External URL** (`general.external_url`) to the address people use, because passkeys belong to that
name.

## Setting one up

- **At your first sign-in:** after your password, choose **Passkey** instead
  of **Authenticator app**, then **Create a passkey**, and follow your
  device's prompt. Sentinel names it after the device. Save the 10 recovery codes
  Sentinel shows; they are shown only once.
- **Later:** in [Your profile](your-profile.md), next to **Passkeys**, choose
  **Add** and give it a name such as "Work laptop". Sentinel may ask you to confirm it is you first.

Add a passkey on each device you use, or one in a password manager that
syncs between them.

## Signing in

- After your password, choose **Use a passkey** and follow the prompt.
- Or choose **Sign in with a passkey** on the sign-in page: your browser
  shows the passkeys it has for Sentinel; pick yours. No password needed.

## Removing one

In [Your profile](your-profile.md), choose **Remove** next to the passkey. Sentinel asks
you to confirm it is you if you have not in the last 5 minutes. If your
account needs a second step you cannot remove the only one; add another
passkey or an authenticator app first.

## Lost device

Sign in with your password and a recovery code, then remove the lost
passkey and add a new one. With no recovery code left, an administrator
must reset the account (see [Two-step sign-in](two-step-sign-in.md)).

Wrong or failed passkey attempts count toward the same lockout as wrong
codes (5 in a row locks the account for 15 minutes). Every passkey added,
removed or used is in the audit log.
