# Sign in with Active Directory

People can sign in to Sentinel with their Windows user name and password. It
is optional: without it nothing changes, and
[local accounts](local-accounts.md) keep working next to it, also when Active
Directory is down.

Groups in Active Directory decide who gets in and what they may do. Sentinel
only reads, and only over an encrypted connection (LDAPS). It never keeps a
Windows password.

You need to be an Administrator in Sentinel.

## 1. Prepare Active Directory

1. **An account to look people up with**, such as `svc-sentinel`. An ordinary
   user account is enough. Give it a long password that does not expire, and
   no administrator rights.
2. **Groups for Sentinel**, such as `Sentinel-Admins` and `Sentinel-Network`.
   Put people in them, or other groups: groups inside groups count.
3. **LDAPS on the domain controllers** (port 636). It works by itself once a
   domain controller has a certificate. With a certificate authority of your
   own (AD CS) that is usually so already.

Sentinel's server must reach port 636 of each domain controller.

## 2. Get the certificate of your certificate authority

Sentinel checks that a domain controller is the real one before it sends a
password. If your own certificate authority issued the certificates of the domain
controllers, Sentinel needs that authority's certificate, **once**. People who
sign in need nothing.

On the server that runs the certificate authority, in a command prompt:

```
certutil -ca.cert ca.cer
certutil -encode ca.cer ca.pem
```

Open `ca.pem` in Notepad and copy everything, from `-----BEGIN CERTIFICATE-----`
to `-----END CERTIFICATE-----`. It is not a secret. With an authority above it,
paste both, one below the other.

- **From a public authority**, such as DigiCert? Leave the box empty.
- **No certificate authority?** The domain controllers need a certificate
  before LDAPS works. One that a domain controller signed itself works too:
  paste that one.
- **When the authority gets a new certificate**, usually after 5 years or more,
  paste the new one below the old one.

## 3. Set it up in Sentinel

In **Admin > Authentication**, under **Active Directory**:

1. Fill in the **domain controllers** with their full names, such as
   `dc01.example.org, dc02.example.org`. Sentinel tries them in this order, so
   enter at least two. Names, not addresses: the certificate is for the name.
2. Fill in the account and its password, paste the certificate, and **Save**.
3. Choose **Test**. It says for each domain controller whether it works, and if
   not, why.
4. Choose **Add group or person**, type the start of the name and pick it. Then
   pick the roles and sites its people get. With **Gets alerts with** they are
   also in that [user group](user-groups.md).
5. In **Test**, type someone's user name to see whether they would get in.
6. Turn on **Let people sign in with their Windows account** and **Save**.

A new domain controller or another account asks for the password again, so that
it is only ever sent where you meant it to go.

**Domain Admins and the other built-in administrator groups cannot be added.**
They have more people in them than you think, and accounts with that much power
should not be typed into other systems. Make a group for Sentinel instead.

**Keep at least one local Administrator.** Sentinel refuses to remove the last
one, so that you can still get in when Active Directory is down.

## Signing in

On the sign-in page, with `jrivera`, `jrivera@example.org` or
`EXAMPLE\jrivera`. The first time, Sentinel helps to set up a
[second step](two-step-sign-in.md). It always asks for that, as a Windows password alone
is not enough.

If a local account has the same name, the name means the local account. The
person from Active Directory then signs in with `jrivera@example.org`.

## What people may do

- **Roles and sites come from the groups alone.** You cannot change them on the
  person.
- **In several groups, people get the roles of all of them, in the sites of all
  of them.** One group without a limit means every site.
- A change to a group in Sentinel counts at once.

## Keeping up

Every **15 minutes** Sentinel asks Active Directory who is in the groups. New
people get an account, so you can add them to alerts before they first sign in.
Names and email addresses follow.

Someone whose account is turned off, has expired or is gone, or who is in none of
the groups any more, is **signed out and gets no more alerts** within those 15
minutes. Their [API tokens](api-tokens.md) stop too. The account stays, marked
**No access** in **Admin > Users and roles**, and works again when they are back.

**Sync now** does it at once. To put someone out only here, turn their account off
in **Admin > Users and roles**.

If Active Directory does not answer, nobody loses anything: people stay signed in,
and Sentinel tries again after 5 minutes. Meanwhile nobody can sign in with a
Windows password. The card and [System health](system-health.md) say why. API
tokens stop when Active Directory has not confirmed their owner for 24 hours.

## Together with Sign in with Microsoft

If your accounts are synced to Microsoft 365, people can use both ways and stay
**one person** in Sentinel, with one second step and one place for their alerts.

For that Microsoft has to say which Windows account someone has: in the
[app registration](sign-in-with-microsoft.md), under **Token configuration**, add
the optional claim `onprem_sid` to the **ID** token. **Test sign-in** shows whether
it arrives.

Then what they may do comes from their groups in Active Directory; what Microsoft
groups give counts only for people who have no Windows account. Without a second
step in Sentinel, they are asked to use the Microsoft button.

Someone who already had two accounts keeps the one from Active Directory; the other
is turned off.

## Wrong passwords

After a few wrong passwords in a row Sentinel stops asking for at least 15 minutes:
two tries before your domain would lock the account, and 10 at most. So nobody can
lock Windows accounts through Sentinel, and at Windows the account still works.

## Messages and what they mean

| Message | What to do |
| --- | --- |
| Its certificate was issued by "…", which is not the one in the certificate box | Paste the certificate of the authority it names (step 2) |
| Its certificate is for another name | Enter the full name of the server, as in its certificate, not its address |
| It refused the connection | The domain controller has no certificate for LDAPS yet, or a firewall blocks port 636 |
| Its name was not found in DNS | Sentinel's server must use a DNS server that knows your domain |
| The account to look people up with was refused | The user name or password is wrong, or the account is locked, expired or turned off |
| It has more than 2000 people | Use a smaller group for Sentinel |
| Your Windows password has expired | Change it on a Windows computer, then sign in |

The person who signs in sees only that it did not work. The reason is in the
[audit log](audit-log.md).
