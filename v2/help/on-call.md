# On-call

**Alerting > On-call** shows how alerts reach your team: the
[user groups](user-groups.md), your day and night hours, what each
[action](alerts.md) does, and who has taken which serious problem.

On-call itself is **off** at first, and nothing here needs it. Turn it on
when the people of a group take turns instead of all getting every alert.

## Take turns

1. Make a [user group](user-groups.md) with the people who take turns.
2. On **On-call**, choose **+ Rotation** and pick the group. Set the order,
   how many days a turn lasts, the day of the first turn and the time of
   day when turns change.
3. In **Actions**, let a step tell **On call: (your group)** instead of the
   group. Later steps can still tell the whole group if nobody acknowledges.
4. Choose **Turn on on-call**.

The table shows who is on duty, until when, and who is next.

## Vacations and swaps

Choose **Cover** next to a rotation and say who takes over, from when until
when. It can be a few hours or several turns. Two people cannot cover the
same time. Remove a cover in the same window.

## When nobody is on duty

An alert never waits for someone who is not there. The **whole group** is
told instead when:

- on-call is turned off, or the first turn has not begun;
- the person's account is turned off, or they left the group;
- a message cannot reach them: none of their media is on at that hour, or
  they may not see that host.

Someone whose media are only for more severe problems counts as reached. Then
nobody hears of the minor ones, just as they chose.

## Who watches Sentinel?

Sentinel cannot tell anyone that it is down itself. See
[who watches Sentinel](who-watches-sentinel.md).

You need the **Manage settings** permission for every site. For scripts:
`/api/v2/on-call`, see [the API](api.md).
