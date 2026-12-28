# Let Sentinel sign in to a device

Sentinel signs in to switches and firewalls over SSH to read their
configuration ([Config backup](config-backup.md)). It types only a few commands that read, such as
`show running-config`, and ping and traceroute when someone starts them under
[Network tools](network-tools.md). They are built in: nobody can make it type anything else.

## 1. Give the device a user

Make a user that is only for Sentinel and can only read, with a long password
of its own. In the examples, replace `LONG-PASSWORD`.

### Cisco IOS and IOS-XE

SSH has to be on. A new switch needs a name, a domain and a key first:

```
configure terminal
hostname acc-sw-01
ip domain-name example.org
crypto key generate rsa modulus 2048
ip ssh version 2
line vty 0 15
 login local
 transport input ssh
end
```

Then the user. Level 3 may do little; the second line lets it see the whole
configuration, and nothing more:

```
configure terminal
username sentinel privilege 3 secret LONG-PASSWORD
privilege exec level 3 show running-config view full
end
write memory
```

Newer versions (IOS-XE 16 and later) also need `file privilege 3`. Without
these lines, a switch leaves out what the user may not change and does not say
so. Sentinel notices, and tells you instead of keeping half a configuration.

#### Ping and traceroute

[Network tools](network-tools.md) can ping and trace from the switch. Only if
Sentinel says there that the switch did not allow it, add these lines. They also mean
that users below level 3 can no longer use the two commands:

```
configure terminal
privilege exec level 3 ping
privilege exec level 3 traceroute
end
write memory
```

If your switches use TACACS+ or RADIUS, give the user the same rights there.

To sign in as yourself for this, use [your own credentials](your-credentials.md).

### FortiGate and FortiSwitch

Under **System > Administrators**, add an administrator with a profile that may
only read (**super_admin_readonly**, or one of your own with **Read** for
everything), and set **Trusted hosts** to the address of the Sentinel server. SSH has to be allowed on
the interface that Sentinel reaches.

### EdgeSwitch

SSH is on by default since firmware 1.7.4. Before that, turn it on under
**System > Management Access > SSH**. An EdgeSwitch shows its configuration only to an administrator, so the user needs level 15. If the
switch has an enable password, enter it in the credential too.

## 2. Add it to Sentinel

1. Under **Configure > Credentials**, choose **+ Credential** and the kind
   **SSH**.
2. Enter the user, and its password or private key.
3. Under **May be used in**, choose only the folders with these devices.
4. Choose a host under **Test on a host**, then **Test**. It signs in, reads the
   device's name and signs out.
5. **Save**, then choose the credential as **SSH credentials**: in the
   settings of a folder under **Folders and sites**, or on the host's page.

A key is safer than a password: the device never gets anything it could use elsewhere.
Save it without a passphrase. The credential shows the public half, to put on
devices.

## Old switches

Some switches only have encryption that is not safe today. Sentinel then says
**The device only offers old encryption**. Update the device's software if
you can. If not, set **Old SSH encryption** to **Allowed** on that host, not on a
folder with newer devices.

## When the device has another key

Every device proves who it is with a key. Sentinel remembers the first one it
signed in to. When a device shows another one, Sentinel sends no
password and says so. See [Identity changed](config-backup.md#identity-changed).

## Settings

| Setting | Key | Default |
| --- | --- | --- |
| SSH credentials | `ssh.credentials` | None; up to 5, tried in order |
| SSH port | `ssh.port` | 22 |
| Old SSH encryption | `ssh.old_encryption` | Not allowed |
