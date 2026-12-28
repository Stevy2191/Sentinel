# Bulk edit and Clone host

## Change many hosts at once

Select hosts on the **Hosts** page and choose **Bulk edit**. You can:

- **Move** them to another folder (they then take that folder's settings
  and tags).
- **Set or clear tags.** Setting a tag puts it on each host. **Clear**
  removes the tag set on the host, so it inherits from its folder again.
  Site always comes from the folder; move hosts to change it.
- **Set or remove labels.** Setting `rack:A1` replaces a host's own `rack`
  label. Labels that Sentinel sets itself (such as `vendor`) cannot be
  changed by hand.
- **Override settings** such as the check interval, or **inherit** them
  again from the folder or a rule.

Up to 1,000 hosts at a time.

## Preview first

Nothing changes until you have seen the **preview**. It lists every host
that changes and, for each one, what it was and what it becomes, with
where each value comes from. It also shows knock-on changes: a host moved
to the Annex folder shows the Annex check interval it will inherit. Hosts
that are already as you asked are counted but not listed.

Press **Apply** to make exactly those changes, or **Later, with other
changes** to [leave them for review](pending-changes.md). If someone changed one of
the hosts after your preview, Sentinel stops and asks you to look at the
new preview. Nothing is applied halfway: either every host changes or
none does.

If your role only covers some host groups (for example, network devices),
you can only pick hosts in those groups, and an edit that would move a
host out of them (for example, changing a switch's Role to server) is
refused.

## Clone host

On a host's page, choose **Clone** to add a similar device quickly. Give
the new host its **name** and **address** or **DNS name**, and optionally a
different folder. The clone copies:

- its **services** with their settings and saved sign-ins, turned off or
  paused if they were;
- its **triggers**;
- the check mode and port, notes and links;
- settings overridden on the host;
- tags and labels set by hand.

**Checks move to the new host.** Where a service, link or trigger names the
old host's address, DNS name or name, the clone uses its own: a website
check of `https://10.20.0.80:8006` becomes `https://10.20.0.81:8006`. Any
other address, such as a shared website, stays as it was.

**Push checks** get an address of their own, shown once after you press
**Clone**. Put it in the new host's job.

A service that cannot run yet is copied **paused**, and its note says what
it needs. This happens when:

- it needs an IP address or DNS name that you did not give the clone, for
  example a DNS check that asks the host itself;
- it signs in with a saved password and you may not edit the host you
  copied: enter the password again.

The clone does not get the old host's extra addresses, history, automatic
tags and labels (Sentinel fills those in again), or its enabled, disabled
or paused state: a clone starts enabled.

Every bulk edit and clone is recorded in the audit log, host by host.
