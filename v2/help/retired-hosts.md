# Retired hosts

A switch is replaced or a server is switched off for good, and its host stays
red in Sentinel. When a host has been down for 30 days, Sentinel lists it and
asks whether it is gone. It never removes a host by itself.

## Clear them out

When there are such hosts, the [Hosts](hosts.md) page says so in a line at the
top. Open it to see each host, since when it is down and how long it was up
before that.

- **Remove…** deletes the host with its services and measurements. Its
  outage history stays, so reports about the past still add up.
- **Keep** takes it off the list. It comes back only if the host is up again and
  later down for as long once more.

Check several to keep or remove them at once. If one of them has come back up
in the meantime, nothing is removed and the list is loaded again.

You see the hosts you may edit.

## Which hosts are listed

Hosts that are **down** for the whole time. These do not count:

- time in a planned [downtime](downtime.md)
- hosts that are paused or disabled
- hosts behind something else that is down
- hosts without a host check, such as websites

## Change the 30 days

Choose **Change the 30 days** on the page, from 7 days on. You need the
**Manage settings** permission.

For scripts: `/api/v2/hosts/retired`, see [the API](api.md).
