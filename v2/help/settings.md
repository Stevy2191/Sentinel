# Settings

**Admin > Settings** has everything about the server itself on one page.
Change what you need and choose **Save** at the top; either everything is
saved or, if a value is wrong, nothing. Saving asks for your second step
if you have not used it in the last few minutes. Changes work at once,
without a restart.

It needs the **Manage settings** permission. The mail server and the
address people use can only be changed by an Administrator: links to reset
a password are built from them, so whoever sets them could collect those.

## General

- **Server name**: in the browser tab and in messages, such as
  *Sentinel HQ*.
- **Address people use**: such as `https://monitor.example.org`. Links in
  emails start with it. Passkeys belong to its name, so after a change
  people sign in with their other second step and add a passkey again.

The **time zone** and how often things are checked are shown under
**What every host starts from**. They belong to the top folder, *All
hosts*, so change them in [Folders and sites](folders-and-sites.md).

## Mail

Needed for [invitations and forgotten passwords](invitations-and-password-reset.md).

1. Fill in the mail server, its port and the encryption it uses, and a
   sender such as `Sentinel <sentinel@example.org>`.
2. If the server wants a sign-in, add the user name and password. A saved
   password is never shown again; typing a new one replaces it.
3. **Save** at the top, then **Send a test email…** under the mail
   settings. The button works once everything in the box is saved. If the
   mail server refuses, its answer is shown.

When you change the mail server or turn encryption off, Sentinel asks for
the password again, so that a saved one is never sent to another server.

## Who watches Sentinel?

An address outside that Sentinel calls every minute while all is well, so
that someone notices when this server goes down. See
[Who watches Sentinel?](who-watches-sentinel.md).

## How long data is kept

See [How long data is kept](data-retention.md) for what each kind is and
how much disk it takes. **A shorter time deletes the older data for good.**

## Network tools

What port and certificate checks may ask besides hosts in Sentinel. Only an
Administrator can change it. See
[Network tools](network-tools.md#what-tools-may-ask).

## Time periods

Named hours that alerts use, such as Business hours. See
[Time periods](time-periods.md).

## Look

The theme and jokes for everyone who has not picked their own in
[Your profile](your-profile.md).

**Jokes in alerts** puts one funny line at the end of alerts about a new problem and one
that is over, after all the facts: "Somewhere a fan is giving everything it has." It is off
until you turn it on. A Disaster never has one, and neither do text messages, webhooks,
tickets and reports.

**Living eye** lets the eye on the sign-in page burn, look around and
react as people sign in: it shuts while a password is typed, for example,
and turns red when it is wrong. The small
one in the logo, at the top left of every page, moves a little too.
Turned off, both stand still. It is apart
from **Jokes**, so you can have either without the other.

## Map of the sites

What the map under **Visualize > Maps** stands on: nothing, streets from
OpenStreetMap, or your own map server. Only an Administrator can change it, because
that server then sees who looks at which place. See [Maps](maps.md).

**Address search** is who finds the position of a site's address: OpenStreetMap, your own
search server, or nobody. See [Search for an address](maps.md#search-for-an-address).

## Advanced

How many checks of each kind may run at once. The defaults suit hundreds
of devices. Raise one only when [System health](system-health.md) shows
checks running late; see [How checks are scheduled](check-scheduling.md).

## Set from outside

Most of these can get their first value from an environment variable, for
example in Docker Compose; see
[Server configuration](configuration.md). After that, what is saved here
wins.
