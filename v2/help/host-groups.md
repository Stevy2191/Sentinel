# Host groups

A **host group** is a named set of hosts, such as "Core switches" or
"Courthouse servers". Rules, downtimes, alert actions and reports can then
point at the group instead of listing hosts one by one.

## Who is in a group

A host is in a group when it **matches the group's conditions** or was
**picked by hand**. Sentinel works membership out each time it is asked, so
a host that moves folder, gets a new tag or loses a label joins or leaves
its groups at once.

Conditions can be:

- **Folder:** hosts in a folder. Subfolders count unless you turn
  **Include subfolders** off.
- **Tag:** hosts whose tag is a given choice, such as Role: core or
  Site: Annex. This is the tag the host ends up with, wherever it came from
  (the host, a folder, automatic or the default). See
  [Tags and labels](tags-and-labels.md).
- **Label:** hosts with a label key, such as `app`, or with an exact key
  and value, such as `app:dns`.

Conditions on the **same thing are alternatives**, and **different things
must all match**:

| Conditions | Members |
| --- | --- |
| Folder HQ, Folder Annex | hosts at HQ **or** Annex |
| Role: core, Role: distribution, Criticality: high | core **or** distribution hosts that are **also** high criticality |
| Site: HQ, label `app` | HQ hosts that have an `app` label |

A group with no conditions holds only the hosts picked for it. Picked hosts
stay in the group whatever their folder, tags or labels.

## Making and changing groups

Making, changing and deleting host groups needs the **Edit inventory**
permission and access to every site, because a group can span sites. People
limited to some sites see every group, but only the members, folders and
sites in their scope.

A folder, site, tag group or tag choice that a host group matches on cannot
be deleted. Sentinel names the group, so you can change it first.

The host page lists the groups each host is in.
