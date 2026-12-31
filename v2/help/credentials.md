# Credentials

The sign-ins Sentinel uses to read your devices over SNMP, and their
configuration over SSH. You find them under
**Configure > Credentials**, with the **Manage credentials** permission.

They are stored encrypted. A community or password is never shown again after
saving, not even to an administrator.

Everyone with the permission sees that these exist, and others can have Sentinel use them.
For a sign-in that only you use, add it to
[your profile](your-credentials.md) instead.

## Add one

1. Choose **+ Credential** and give it a name, such as `network-ro`.
2. Choose the kind. Use **SNMPv3** where the device can: it signs in with a
   password and encrypts what is sent. **SNMPv2c** and **SNMPv1** send their
   community over the network as plain text.
3. Fill in the same values as on the device. Give the device a user or
   community that can only read; Sentinel never writes over SNMP. For **SSH**, see
   [Let Sentinel sign in to a device](ssh-sign-in.md).
4. Under **May be used in**, choose the folders and host groups where it may be
   used, and no more than needed: whoever may add hosts there can have Sentinel
   send it to an address of their own. See below.
5. Under **Test on a host**, choose a host and **Test**. This works before you
   save, too. It shows what the device says it is, or what went wrong.
6. **Save**.

| SNMPv3 setting | What it is |
| --- | --- |
| **User** | The user name on the device |
| **Auth** | How the password is checked. SHA-256 where the device can, else SHA-1 |
| **Privacy** | How it is encrypted. Some devices make the longer AES keys Cisco's way: try **AES-256 (Cisco)** if **AES-256** fails with the right password |

## Say which hosts use it

A new credential is not used until a setting chooses it:

- **For many hosts:** open a folder under **Folders and sites**, and choose
  **Change** beside **SNMP credentials**. Every host inside takes it from there.
- **For some of them:** add a rule under **Thresholds and settings > SNMP**.
- **For one host:** choose **Change** beside **SNMP credentials** in the
  settings on its page.

You can choose up to five. A host tries them in that order until the device
accepts one, so put the most common first.

## May be used in

Whoever can add a host decides its address, and Sentinel sends the credential
there. **May be used in** limits that: a credential is never sent to a host
outside its folders and host groups, whatever a setting says. Choose only the
folders with your devices if others may add hosts elsewhere.

In the lists where you choose one, those that are not meant for that place are
grayed out.

## Change or delete one

Leave a password or community empty to keep the saved one. A credential that a
setting still chooses cannot be deleted; **Used by** says where that is.

**▲ Last try failed** means that the last device it was tried on did not accept
it, or did not answer. Open the credential to see which one, and why.

If a device does not answer at all, check its address, whether SNMP is on,
whether a firewall is between them, and whether the device only answers certain
addresses. With SNMPv1 and SNMPv2c a device also stays silent when the community
is wrong.

**The device answers, but gives no data** means that the credential is right and
the device lets it read nothing. Check its SNMP view there: see
[Add a device](add-a-device.md).

For scripts: `/api/v2/credentials`, see [the API](api.md).
