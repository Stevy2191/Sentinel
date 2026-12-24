# Tickets in Zoho Desk

Sentinel can open a ticket in Zoho Desk for a problem, keep it up to date,
and close it with a report when the problem is over. Each problem gets one
ticket, however often people are alerted.

You need the **Manage settings** permission, and access to every site.

## Connect

Do this as a Zoho agent who may open and close tickets in every department
you want to use. Sentinel's tickets and comments are shown as coming from
that agent, so an agent of its own is clearer.

1. In Sentinel, open **Configure > Integrations** and press **Set up** at
   *Tickets: Zoho Desk*, then **Connect**.
2. In [Zoho's API console](https://api-console.zoho.com/) (the one of your
   data center, such as `api-console.zoho.eu`), add a **Self Client**.
3. Under **Generate Code**, paste the scope that Sentinel shows, choose 10
   minutes, and pick your Zoho Desk portal if it asks.
4. Copy the client ID, the client secret and the code into Sentinel, choose
   your data center, and press **Connect**.

Zoho never has to reach Sentinel, so this works behind a firewall.

Then choose where tickets go, enter the **contact email** they are filed
under, and save. **Send a test ticket** opens a real ticket called
"[Sentinel test]", comments on it and closes it.

## Which problems get a ticket

Nothing opens tickets until an action says so. In **Alerting > Actions**,
open an action, add a step, and choose **open a ticket** instead of *tell*.
With "After 10 min", problems that are gone by then get none. The step also
runs when someone acknowledged the problem, unless you turn that off.

A person can open one too: **Open ticket** on the
[page of a problem](problem-page.md).

## Who gets it

Rules are looked at from top to bottom, and the first that fits decides the
department, the person and the fields. Tags work well: `Category` is
`Network` to the network admin, `Category` is `Servers` to the systems admin,
and everything else to the help desk.

## Fill in your categories

Sentinel can fill in the fields your team uses to sort tickets, such as a
type and categories.

- **Filled in on every ticket** is for what is always the same, such as a
  type *Incident*.
- **Fill in fields** in a rule is for what depends on the problem. For
  switches, add a rule with the tag `Role` and the choices `core`,
  `distribution` and `access`, and choose the categories that you use for a switch that is down. If a rule fills in a field that
  every ticket has, the rule wins.

The lists show what your department's recent tickets have. Once you choose a
category, the values that were used with it come first in the other lists. If
one is missing because no recent ticket has it, choose **Type another** and
spell it exactly as at Zoho.

**Send a test ticket** can fill in the ticket like one of your rules, so you
can check it at Zoho.

If Zoho does not accept a person or a value any more, for example because
someone left, the ticket is opened without it and the problem's timeline says
so. Tickets that are open already are not changed.

## What a ticket says

| Field | Holds |
| --- | --- |
| Subject | What is wrong and the site: "core-sw-01 is down at HQ" |
| Description | What the check said, the host, address, folder and service, since when, the hosts that are cut off by it, and a link to the problem |
| Priority | High for High and Disaster, Medium for Average and Warning, Low for Information |
| Comments | Who is on it, what people wrote in Sentinel, and changes of severity. Only agents see them |
| Resolution | The report, once it is over |

## When it is over

The report says when it began and ended, how long it lasted, what was done
meanwhile, and what fixed it. The fix is what a person wrote: tick **This
fixed it** when you comment on the problem. If nobody did, the report says
that nobody wrote one down.

- **Less severe tickets close by themselves.**
- **High and Disaster tickets wait** until someone says what fixed it, in
  Sentinel with **This fixed it** or by filling in the resolution at Zoho and
  closing the ticket there. The worst severity it had counts. **Wait for the
  fix** changes from which severity on, or turns waiting off.

While a ticket waits, its problem stays on the [Problems](problems.md) page,
marked **Needs a fix note**. It does not count as open.

A resolution that a person wrote at Zoho is never replaced.

If the same thing fails again within 24 hours, its ticket is opened again
instead of a new one. You can change the hours.

## What comes back from Zoho

Sentinel looks at open tickets every few minutes. Comments show in the
problem's timeline, and the problem shows the ticket's status and who has it.
With many open tickets it takes longer, because Zoho limits how often
Sentinel may ask.

Closing a ticket at Zoho does not close the problem: that is over when the
check is fine again. It adds an entry to the timeline.

## Link existing ticket

**Link existing ticket** on a problem is for a ticket that you opened
yourself. Sentinel shows its number and link on the problem, but does not
update or close it. To have Sentinel open one and look after it, use **Open
ticket** instead.

Once a problem has a ticket, the button is called **Edit ticket**. If
Sentinel opened that ticket and you enter another number, or none, Sentinel
no longer updates or closes it. Enter its number again to undo this: Sentinel
then tells Zoho what it missed.

To add something to the ticket, comment on the problem instead.

## If something goes wrong

- **Zoho cannot be reached:** Sentinel keeps what it has to say and tries
  again for a day. After a few minutes the problem's timeline says so.
- **A ticket could not be opened:** the timeline says why. **Open ticket**
  tries again.
- **"trouble" on the Integrations page:** open the settings to see the last
  error. If Zoho no longer lets Sentinel in, press **Connect again** with a
  new code.
- **At most 60 new tickets an hour** are opened, so one bad night does not
  bury the desk. The others follow as soon as there is room, if they are
  still problems.

**Disconnect** makes Sentinel forget its sign-in. To take it back at Zoho as
well, delete the Self Client in the API console.
