# First-run setup

The first time you open a new Sentinel in a browser, it shows **Welcome to
Sentinel** at `/setup`. Setup creates your admin account and takes a few
optional steps. Everything after the first step can be skipped and done
later.

## The setup code

So that nobody else who reaches a new server first can claim it, setup
asks for a **setup code** such as `K7QM-3XPA`. The server writes it to its
log when it starts with no accounts (look for `setup_code`).

Dashes and capitals do not matter. If the log is gone, or after five wrong
tries (the code is then replaced and the new one logged), print a fresh
code:

```
sentinel-server setup-code
```

Once the admin account exists there is no code, and `/setup` sends people
to sign in instead.

## Bring over another Sentinel

If you have a backup of another Sentinel, choose **Have a backup of another
Sentinel? Restore it instead** under the first step. It takes the place of the
rest of setup: see [The server is gone](restore.md#the-server-is-gone).

## 1. Your account

A **local account** on this Sentinel: your name, a user name, an email
(for alerts and password resets) and a password of at least 14 characters
(see [Local accounts and passwords](local-accounts.md)). You do not need
Active Directory; it can be connected later in **Configure >
Integrations**, and this account keeps working alongside it.

Then choose your **second step at sign-in**: an **authenticator app**
(scan the QR code) or a **passkey** (Windows Hello, a phone, a security
key; it needs Sentinel's address set or HTTPS, see
[Passkeys](passkeys.md)). You get 10 **recovery codes**: print or save
them. See [Two-step sign-in](two-step-sign-in.md).

## 2. Server basics (optional)

- **Name**, shown in the title bar and in messages (default `Sentinel`).
- **Address** people and agents use to reach Sentinel, such as
  `https://monitor.example.org`. Links in emails use it.
- **Time zone** for **All hosts**. Folders and sites can set their own
  (see [Folders and sites](folders-and-sites.md)).

## 3. First devices (optional)

Give a device a name and its IP address or DNS name; Sentinel starts by
pinging it. Add as many as you like, and more checks later on each one's
page (see [Hosts](hosts.md)). Scanning a subnet comes in a later version.

## 4. Alerts (optional)

Choose how you want to hear about problems: **Email** (with your mail
server), **ntfy**, **Microsoft Teams** or **Webex**. **Save and send a test**
shows at once whether it works. From then on you hear of High and Disaster
problems. More ways, and who hears what, are in **Configure > Integrations**
and **Alerting**; see [Alert channels](alert-channels.md) and
[Alerts](alerts.md).

**Finish** (or **Skip the rest and open Sentinel**) ends setup. You can change everything later in
**Configure**.

## If something goes wrong

- *"The setup code is wrong"*: use the newest code in the log, or print a
  fresh one as above.
- *"This Sentinel is already set up"*: an account exists; sign in. If you
  lost the admin's password and second step, see
  [Two-step sign-in](two-step-sign-in.md).
- You created the account but closed the browser before setting up the
  second step: sign in with the user name and password; Sentinel asks for
  the second step first, then takes you back to the rest of setup.
