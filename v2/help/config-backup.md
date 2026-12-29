# Config backup

Every night Sentinel copies the configuration of your switches and firewalls, and shows
what changed since the copy before. When one breaks, you have what was on it.

It works with Cisco IOS and IOS-XE, FortiGate, EdgeSwitch, and a FortiSwitch that is not
managed by a FortiGate.

## Turn it on

1. [Give Sentinel a sign-in](ssh-sign-in.md) that can only read, and choose it as **SSH
   credentials** for the host or its folder.
2. Sentinel makes the first copy within a minute. After that it copies every night at 1:00, in the time zone of
   **All hosts**.

What a device runs comes from SNMP. For a device without SNMP, set **Configuration
system** on its **Settings** tab.

## See how it is going

**Tools > Config backup** lists the devices.

| Backup | Means |
| --- | --- |
| **Backed up** | The last copy worked |
| **Running**, **Waiting** | It is being copied, or will be in a moment |
| **Start by hand** | A [rule](discovery.md#add-devices-automatically) added the host. Check that it is yours, then choose **Back up now** on its **Configuration** tab |
| **Failed** | The last try did not work; the reason is below it |
| **Identity changed** | The device has another SSH key. See [below](#identity-changed) |
| **No sign-in** | No SSH credential is meant for it |
| **Off** | **Configuration backup** is off for it |

**Back up all now** copies them without waiting for the night, except those that say **Start by hand**. A host has
**Back up now** on its **Configuration** tab. Both need **Work on problems**. With **Sign in as**
beside it, you can use [your own credential](your-credentials.md) for that one copy. The nightly copies
always need a shared one.

## See what changed

The **Changes** tab lists every change on every device. Click a device to see the
change. On the host's **Configuration** tab, choose a version at the left:

- **What changed** shows the lines that are new (**+**) and those that are gone
  (**−**). Under **since**, choose another version to compare with.
- **Whole configuration** shows all of it. **Download** saves it as text.

The same configuration again is no new version. What changes by itself, such as the
time of the last save, does not count. A FortiGate shows its passwords encrypted anew each
time, so a changed password alone is not noticed there.

## Passwords

Passwords, keys and SNMP communities show as `••••••`. A line says **new secret** when
only its password changed. **Show secrets** shows the text as the device has it. That
needs the permission **See secrets in configurations**, which only Administrators have at first, and
your second step. Each time is in the [audit log](audit-log.md).

The copies are encrypted in the database, and in [backups](backups.md).

## Put a configuration back

Sentinel only reads, so putting one back is your work: choose the version, then **Show
secrets** and **Download**. A FortiGate encrypts its passwords with a key of its own, so another
FortiGate may not take them.

## Problems it reports

| Check | Says |
| --- | --- |
| **Configuration backup** | Warning after 3 nights without a copy, or when the device has another SSH key |
| **Configuration changed** | Information for 15 minutes after a copy found a change. To get a message for each, add an [action](alerts.md) for this check |
| **Configuration rules** | The device breaks a [rule](config-rules.md) that makes a problem |

Sentinel adds these checks itself. Pause one you do not want.

## Identity changed

The device answered with another SSH key than before, so Sentinel sent no password. After a replacement or a
factory reset that is right: open the host's **Configuration** tab, compare the
fingerprint with the one the device shows, and choose **Accept the new key**. Otherwise find out who answers
at that address first.

## Settings

| Setting | Key | Default |
| --- | --- | --- |
| Configuration backup | `config.backup` | On |
| Configuration system | `config.system` | Found over SNMP |

Set them on a host, a folder, or with a [rule](thresholds-and-settings.md). Old versions are
kept for 2 years, and the newest one of each device always. Change it under **Admin >
Settings**.
