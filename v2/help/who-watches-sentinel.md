# Who watches Sentinel?

A server that is down cannot tell you so. Sentinel can call an address
outside every minute while all is well. A service there raises the alarm
when the calls stop, because the server is down, its network is cut off, or
Sentinel no longer checks or alerts.

## Set it up

1. Get an address from one of these:

   | Service | How |
   | --- | --- |
   | [Healthchecks](https://healthchecks.io) (or your own copy of it) | Add a check with a **period of 1 minute** and a **grace time of 5 minutes**, and copy its ping URL |
   | Uptime Kuma | Add a monitor of the type **Push** with an interval of 60 seconds and 5 retries, and copy its push URL |
   | Another Sentinel | Add a [push check](push-checks.md) that expects a push every minute, and copy its URL |

2. In that service, set who it tells, in a way that works **without** this
   server: not through a mail server or an ntfy that runs beside Sentinel.
3. In **Admin > Settings**, under **Who watches Sentinel?**, paste the
   address and choose **Save**.
4. **Send one now**. The card says whether it arrived.
5. Try it: stop Sentinel for 10 minutes and see that you are told.

The service must run somewhere else: on the same machine it goes down with
Sentinel, and behind the same internet line nobody hears it when the line is
cut.

## What the state means

| State | Meaning |
| --- | --- |
| OK | The last call arrived |
| Waiting | The first one goes out within a minute |
| Not arriving | The address did not answer as it should; the reason is shown |
| Held back | Sentinel runs but does not check or alert, so it does not say that all is well |

It is also on [System health](system-health.md). The calls hold nothing
about your network. The address is encrypted and never shown again, since
whoever knows it could say that all is well.

**Turn off** removes the address. Pause the check in the other service too,
or it raises the alarm.
