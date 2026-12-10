# Users, roles and sites

Every account has one **role**, which says what it may do, and an optional
**scope**, which says where. Administrators and people with the **Manage
users** permission change them on the **Users** page.

## Built-in roles

| Role | Can |
| --- | --- |
| **Administrator** | Everything, everywhere. Never limited to sites. |
| **Operator** | Read everything in scope, work on problems, use network tools |
| **Viewer** (default) | Read everything in scope |

Built-in roles cannot be changed. New accounts are Viewers unless the
invitation says otherwise; the account made during first-run setup is an
Administrator.

## Your own roles

Make a role from these permissions (everyone can read what is in their
scope):

| Permission | Allows |
| --- | --- |
| **Edit inventory** | Add and change folders, sites and hosts, and their settings |
| **Work on problems** | Acknowledge, comment, schedule downtime and check now |
| **Use tools** | Network tools such as ping and traceroute |
| **Manage users** | Invite people and set their roles and site scopes; edit roles |
| **Manage settings** | Server settings and integrations |
| **Read the audit log** | See who changed what and when |

Changing a role signs out everyone who has it, so the change applies at
once. A role can be deleted only when nobody has it and no open invitation
gives it.

## Limiting someone to sites

Pick one or more sites or folders as a person's **scope**. They then see
only those folders, everything below them, and the hosts in them; to them,
the rest of Sentinel does not exist. With no scope, they see every site.

- They cannot move or delete the folders they are limited to, or put
  anything outside them.
- A folder anyone is limited to (or invited with) cannot be deleted.
  Change their scope first.

## Inviting people

**Invite** sends an email with a one-use link (see
[Invitations and password reset](invitations-and-password-reset.md)). Pick
the role and scope in the invitation; the account gets them when the link
is used.

## Safety rules

- There is always at least one Administrator: the last one cannot be given
  another role.
- Changing someone's role or scope signs them out everywhere.
- Changes to users and roles ask you to confirm with your second step if
  you have not used it in the last few minutes.
- People who manage users without being Administrators can only give roles
  whose permissions they have themselves (never Administrator), only within
  their own sites, and cannot change an Administrator or anyone with more
  access than they could give.
- Every change is in the [audit log](audit-log.md).
