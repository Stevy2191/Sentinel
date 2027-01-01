# Users, roles and sites

Everyone who signs in can **see** everything in their scope: every host,
its details and its problems. Roles decide what a person may **change**,
and where. Administrators and people with the **Manage users** permission
set them in **Admin > Users and roles**.

A person can have **several roles**; they may do whatever any of them
allows. An optional **scope** limits which sites they see at all.

## Built-in roles

| Role | Can |
| --- | --- |
| **Administrator** | Everything, everywhere. Never limited to sites. |
| **Operator** | Work on problems and use network tools, everywhere |
| **Viewer** (default) | Read everything in scope |

Only Administrators can make [API tokens](api-tokens.md), unless a role of
your own gives **Use the API**. Viewers have no **Admin** pages. What a built-in role allows cannot be
changed, only its [start page](#start-page). New accounts are Viewers unless the
invitation says otherwise; the account made during first-run setup is an
Administrator.

## Your own roles

A role is a list of **grants**. Each grant gives some permissions either
**everywhere** or only on hosts in chosen [host groups](host-groups.md).

| Permission | Allows | On host groups? |
| --- | --- | --- |
| **Edit inventory** | Add and change hosts, their settings, tags and labels; everywhere: also folders, sites and host groups | yes |
| **See secrets in configurations** | See the passwords and keys in the [copies of device configurations](config-backup.md); without it they are hidden | yes |
| **See who watches what** | See who watches or watched what on [media servers](media-servers.md); without it only how many streams there are | yes |
| **Work on problems** | Acknowledge, comment, schedule downtime and check now | yes |
| **Use tools** | [Network tools](network-tools.md) such as ping, traceroute and port checks | yes |
| **Change network devices** | Run commands on and push configuration to switches, routers and firewalls | yes |
| **Act on servers** | Run actions and scripts on servers | yes |
| **Manage users** | Invite people and set their roles and site scopes; edit roles | everywhere only |
| **Manage settings** | Server settings and integrations | everywhere only |
| **Manage credentials** | Add and change the [sign-ins](credentials.md) Sentinel uses on devices, such as SNMP communities, and choose where they may be used | everywhere only |
| **Read the audit log** | See who changed what and when | everywhere only |
| **Make reports** | Make and change [reports](reports.md), send them by email and put them on a schedule; everyone can read those about what they see | everywhere only |
| **Use the API** | Make [API tokens](api-tokens.md), so that scripts can do what the person may do | everywhere only |

### Example: network and systems administrators

1. Make two host groups: **Network devices** (tag *Category* is
   *Network*) and **Servers** (tag *Category* is *Servers*).
2. Make a role **Network admin** with one grant: *Edit inventory* and
   *Change network devices* on **Network devices**, and maybe a second
   grant: *Work on problems* everywhere.
3. Make a role **Systems admin**: *Edit inventory* and *Act on servers* on
   **Servers**.
4. Give each person their role. Someone who does both gets both roles.

The systems administrator still sees every switch and its problems, but
cannot change a switch, run commands on it, or tag it into **Servers**.

Some changes reach many hosts at once, so they need **Edit inventory
everywhere**: folders and sites, host groups, and tags on a whole folder.
A new host can only be added where it will land in a host group the
person may edit (for example by its tags, or a folder the group includes).

Changing a role signs out everyone who has it, so the change applies at
once. A role can be deleted only when nobody has it and no open invitation
gives it. A host group a role uses cannot be deleted; change the role first.

## Start page

A role can open another page than the Overview after signing in, such as
**Problems** for the help desk. Choose **Edit** on the role and pick the
**Start page**; this works for built-in roles too, and signs nobody out.

- What a person picks in [their profile](your-profile.md) goes first.
- With several roles, your own roles go before built-in ones, then the one
  made first.
- Someone who may not open the page gets the Overview.

## Limiting someone to sites

Pick one or more sites or folders as a person's **scope**. They then see
only those folders, everything below them, and the hosts in them; to them,
the rest of Sentinel does not exist. With no scope, they see every site.
Roles apply inside the scope.

- They cannot move or delete the folders they are limited to, or put
  anything outside them.
- A folder anyone is limited to (or invited with) cannot be deleted.
  Change their scope first.

## Adding people

Choose **+ Person**, then one of two ways:

- **You set a first password and tell them.** Works without mail. They
  must pick their own password when they first sign in, and set up a
  second step.
- **Email them a link.** They pick their password themselves. This needs
  the mail settings and the server's address; see
  [Invitations and password reset](invitations-and-password-reset.md).
  Invitations nobody used yet are below the list; **Take back** ends one.

Pick their roles, and leave **Every site** or choose the sites and
folders they are limited to.

People from [Active Directory](active-directory.md) or who
[sign in with Microsoft](sign-in-with-microsoft.md) are not added here. They
appear by themselves, and their roles and sites come from their groups there.
**No access** means that Active Directory does not let them in now; **Edit** says why.

## When someone cannot sign in

**Edit** next to their name has what they need:

- **New password** for a forgotten one. It also ends a lockout and signs
  them out everywhere. They pick their own at the next sign-in. It also deletes
  [their own credentials](your-credentials.md), so that nobody else can use them.
- **Lost their second step** removes their authenticator app, passkeys
  and recovery codes. They set up a new one at the next sign-in. Until
  then their password alone gets in, so be sure it is really them asking.
- **Ask for a second step** decides whether they need an authenticator app or
  a passkey after their password. It is on for everyone you add; see
  [Two-step sign-in](two-step-sign-in.md#turning-it-on-or-off-for-someone).

You change your own password, authenticator app and passkeys in
[Your profile](your-profile.md).

## When someone leaves

Turn on **Turned off** in **Edit**. They are signed out at once, their API
tokens stop working, and they cannot sign in. The account stays, so the
audit log still says who did what. Turn it back on the same way.

To remove a turned-off account for good, press **Delete** next to it. Its
passkeys, API tokens, saved views and access go with it, and someone else
can have the user name. This cannot be undone. The
[audit log](audit-log.md) still shows what they did, under the user name
they had. If you give that name to someone new, the log shows the same name
for both, so pick another one if you need to tell them apart.

## Safety rules

- There is always at least one Administrator with a local account: the
  last one cannot lose the role or be turned off. Nobody can turn off their own account.
- Changing someone's roles or scope signs them out everywhere. If they lose
  **Use the API**, their API tokens stop working too, until a role gives it
  back. Revoke them in **Admin > API tokens** to end them
  for good.
- People who manage users without being Administrators can only give
  grants they hold themselves, on the same host groups or fewer (never
  Administrator), only within their own sites, and cannot change an
  Administrator or anyone with more access than they could give; nor can
  they reset those people's passwords or second steps.
- Every change is in the [audit log](audit-log.md).
