# Triggers

A **trigger** is a [trigger expression](trigger-expressions.md) saved on a
host. While the expression is true, the trigger has a problem open; when
it stops being true, the problem closes. Use one when a threshold on a
single check is not enough, for example "CPU averaged over 90 % for
15 minutes".

## Add a trigger

Open the host, then **Triggers** (on a server it is under **Services**), then **Add trigger**:

| Field | What it does |
| --- | --- |
| Name | Shown on the problem, for example `CPU busy`. Unique on the host |
| Show under | The host itself, or one of its services. The problem is listed there, and a metric name without a host is looked up in that service first |
| Problem while this is true | The expression. Opens the problem while true |
| Problem ends when this is true | The recovery expression, optional. Without one, the problem closes when the expression is false |
| Severity | Information, Warning, Average (default), High or Disaster |
| Its problem can be closed by hand | Off by default. Turn it on for events that never end by themselves. A problem closed by hand while the expression is still true stays closed until the expression has been false once |
| Turned on | Off stops the trigger without removing it |

Below the first expression are the names of everything measured on this
host so far: click one to put it in the expression.

As you type, Sentinel underlines a mistake and shows, for each metric,
which check it will read. A metric listed under **Not measured here yet**
may be misspelled, or its first result has not come in.

## Try it on the last 7 days

Before you save, press **Test on the last 7 days** to replay the expression (and recovery
expression) over data already recorded on this host.
Sentinel shows each time it would have fired, what it saw when it opened,
when and why it cleared, how long it would have been firing, and how long
it could not tell for lack of data. A trigger that would have fired fifty
times last week will be noisy: raise the threshold, widen the window or
add a recovery expression, and test again.

The replay evaluates at each recorded value, at most once a minute,
starting with no problem open, so it can differ a little from the live
evaluator that runs every 30 seconds.

## How it runs

Sentinel evaluates every enabled trigger every 30 seconds. A trigger on a
paused host or a paused service does not run.

- **Fires:** a problem opens with the trigger's severity. Its text shows
  each function's value, for example
  `CPU busy: avg(cpu_util, 15m) = 93.2`.
- **Still firing:** the problem's text keeps up with the values.
- **Recovers:** the problem closes with the values that cleared it.
- **No data:** nothing changes. The trigger shows **Unknown** until data
  comes back, so a gap in data never opens or closes a problem by itself.
  To alert on missing data, use `nodata()` in the expression.

## Stop it flapping

A value that hovers around the threshold opens and closes a problem over
and over. Give the trigger a recovery expression with a lower threshold:

```
Expression:           avg(cpu_util, 5m) > 90
Recovery expression:  avg(cpu_util, 5m) < 70
```

The problem opens above 90 % and stays open until the average drops
below 70 %.

## Changing or removing a trigger

The host's **Triggers** tab lists its triggers with what each one last saw:
**Firing** (its problem is open), **Quiet**, **Unknown** (no data), **Off**,
or **Pending** (not evaluated yet). Press **Change** to edit one or delete
it. A service's page shows the triggers under that service too.

- **Renaming** keeps the open problem and its history under the new name.
- **Changing** the expression, the recovery expression or where it is
  shown, or turning it off, closes the open problem ("Trigger changed" or
  "Trigger turned off"). The trigger is evaluated afresh on the next run.
- **Removing** it closes the open problem ("Trigger removed").

Every change is in the [audit log](audit-log.md).

## Who can change triggers

Anyone can see the triggers of the hosts they can see. Adding, changing
and removing them needs the **Edit inventory** permission on the host
(see [Users and roles](users-and-roles.md)).
