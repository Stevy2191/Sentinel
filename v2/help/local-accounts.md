# Local accounts and passwords

Local accounts are a normal way to sign in to Sentinel, for homelabs and
for teams without Active Directory. They keep working when the directory
is down. [Active Directory](active-directory.md) and
[Sign in with Microsoft](sign-in-with-microsoft.md) are optional and can be
set up later.

**Admin > Authentication** shows the rules below in short, and has what you
can choose: whether new passwords are checked online, where local accounts
may sign in from, whether administrators hear of each other's sign-ins, and
how long people stay signed in without doing anything (see
[Signing in](signing-in.md)).

## Password rules

- **At least 14 characters.** There are no rules about digits or symbols:
  a short sentence ("the blue van parks at six") is long, easy to
  remember and hard to guess. At most 256 characters.
- **Not your user name**, and not containing it.
- **Not a known breached password.** Sentinel refuses passwords that have
  appeared in public data breaches, because attackers try those first.
- **Not one of your last five passwords** for this account.

A second step (an authenticator app or a passkey) is asked for as well,
unless an administrator turned that off for the account; see
[Two-step sign-in](two-step-sign-in.md).

## How the breached-password check works

Sentinel sends only the first 5 characters of the password's SHA-1 hash to
the Have I Been Pwned range service (`api.pwnedpasswords.com`) and gets
back every breached hash that starts with them. The password itself, and
the full hash, never leave the server.

**Servers without internet access.** If the service cannot be reached,
Sentinel uses its offline list instead. If no offline list is loaded
either, the password is accepted and Sentinel says it could not be
checked. To stop Sentinel from trying the service at all, set
**Check new passwords online** in **Admin > Authentication**
(`security.breached_password_check_online`) to off.

**Loading an offline list.** Download a list of SHA-1 hashes (one per
line, `HASH` or `HASH:count`, as Have I Been Pwned publishes them; the
most common few million are plenty), copy it to the server, and run:

```
sentinel load-breached-passwords /path/to/list.txt
```

It uses the same database settings as the server, can run while Sentinel
is running, can be run again to add more, and is recorded in the audit
log.

## Lockout

After **10 wrong passwords in a row**, the account is locked for
**15 minutes**; during that time even the right password is refused. A
successful sign-in resets the count. Every attempt, failed or not, is in
the audit log with the address it came from.

To unlock an account early, an administrator gives it a new password in
**Admin > Users and roles** (see [Users, roles and sites](users-and-roles.md)).
If no administrator can sign in, use [the sentinel command](command-line.md)
on the server.

## Where they may sign in from

**Sign in only from these networks** takes addresses and networks, such as
`192.0.2.0/24, 198.51.100.7`. Empty means everywhere. It counts for local accounts
only, with a password or a passkey. People who are signed in stay signed in.

Sentinel refuses a list without the address you are at now. Behind a reverse proxy,
set `SENTINEL_TRUSTED_PROXIES` first, or everyone seems to come from the proxy (see
[Running behind a reverse proxy](reverse-proxy.md)).

**Locked out by it?** On the server, empty the list and try again:

```
docker compose exec db psql -U sentinel -d sentinel -c "DELETE FROM settings WHERE key = 'security.local_networks'"
```

## When an administrator signs in

The other administrators with a local account get an email with the name, the time and
the address, so that nobody uses one unseen. It needs the mail settings. Turn it off
with **Tell the other administrators when one signs in**.

## Changing a password

Changing a password, by the user or by an admin, signs the user out
everywhere: every session and API token of that account stops working.
After an admin reset, the user must choose a new password at the next
sign-in.
