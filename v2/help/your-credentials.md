# Your own credentials

Sign-ins for switches and firewalls that belong to you, such as your RADIUS
user. They are in [your profile](your-profile.md), under **Your credentials**, if your
role lets you **Use tools** or **Work on problems**.

Only you see them. Nobody else can choose, change or list one, administrators
included. The password is stored encrypted and never shown again, not even to you.

## Add one

1. In your profile, choose **+ Credential**.
2. Give it a name, and the user name you have on the devices.
3. Fill in the password, or a private key without a passphrase. If your devices ask for
   an enable password, check the box and fill that in too.
4. **Test** it on a host, then choose **Save**.

## Use it

Choose it under **Sign in as**:

- in [Network tools](network-tools.md#ping-from-a-switch-or-a-firewall), for a ping or a
  traceroute from a device;
- on a host's **Configuration** tab, beside **Back up now**.

Until you choose, Sentinel uses the shared credential of the device. If it has none, one
of yours is chosen already, and is used when you press the button.

This also works for a device that has no shared credential. Sentinel only needs to know
what the device runs, from SNMP or the setting **Configuration system**.

## The first sign-in to a device

The first time, Sentinel shows the address and the SSH key of the device and asks
whether it is the right one. Nothing is sent before you say so. Compare the key with the one the
device shows, if you can. Sentinel remembers your answer, and asks again when the
device has another key.

## What it is not used for

Nothing that runs by itself uses it: no nightly [config backup](config-backup.md) and no
SNMP checks. Those need a shared one under **Configure > Credentials**
([Credentials](credentials.md)).

## When it is deleted

You can delete it at any time. Sentinel deletes all of yours when your Sentinel password is
reset, by an administrator or with the link from an email, because whoever does that
could sign in as you. Changing your password yourself keeps them.

## What others can see

- The [audit log](audit-log.md) says that you added, changed or used a credential of your own, and
  on which device. It does not say its name or user.
- Whoever has full control of the Sentinel server itself, with its files and its
  secret key, could still get at it. The same goes for every password that a server
  keeps.
- The device logs the sign-in under your name.
