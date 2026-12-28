# Time periods

A **time period** is a name for certain hours, such as "Business hours".
Alerts use them: one person may want email around the clock, but texts only
after hours.

Sentinel comes with three:

| Time period | When |
| --- | --- |
| **Always** | Every hour of every day. It cannot be changed |
| **Business hours** | Monday to Friday, 8 AM to 5 PM. Change it to your hours |
| **After hours** | Every time outside business hours. It follows when you change those |

They are on **Settings**, under **Time periods**. One that it is now
inside says **Now**.

## Hours of the week

Pick the days, and from when until when. A period can have several of
these, for example with a lunch break in between. Hours can go past
midnight: Friday 10 PM to 6 AM ends on Saturday morning.

## Holidays and other special days

Add days that differ from the week, such as holidays. On those days the
weekly hours do not count: either the whole day is outside the period, or
only the hours you give are in it. Tick **every year** for days that come
back on the same date, such as December 25. A holiday in business hours is
after hours all day.

## Time zone

A period uses the time zone of your top folder (see
[Thresholds and settings](thresholds-and-settings.md)), unless you choose
another. Daylight saving time is taken care of.

## Who can change them

Everyone can see time periods, because everyone picks one for their own
alerts. Changing them needs the **Manage settings** permission. One that is
in use cannot be deleted.

For scripts: `/api/v2/time-periods`, see [the API](api.md).
