# Reports

**Reports** shows what went wrong in some days, or in
[one incident](incident-reports.md), on a page you can print, send as PDF or
Word, and put your own logo on. Sentinel works out the numbers; you choose
what is in it.

You need the **Make reports** permission to make and change reports. Everyone
can read the ones about sites they see.

## Make a report about a period

1. Open **Reports**, choose **+ New report**, then **A period, once or on a
   schedule**.
2. Pick what comes closest. Everything can be changed:

   | Start | For |
   | --- | --- |
   | **Monthly incident summary** | Leadership: totals, causes, sites, the longest outages, what is still to do |
   | **Quarterly review** | The quarter beside the one before it, and what keeps coming back |
   | **Weekly recap for the team** | Every incident of last week, and planned work |
   | **From scratch** | Only the key figures |

3. Change it at the right. The sheet at the left shows it with your real
   numbers as you go.
4. **Save**. **Make it now** makes one right away, or let a
   [schedule](#send-it-on-a-schedule) do it.

### Parts

Drag a part by its dots to move it (or use the arrow keys there), clear its
box to leave it out, and click its name to change its heading and how it
looks. **+ Add a part** has the rest, and **Your own text** can be there as
often as you like.

| Part | Shows |
| --- | --- |
| Key figures | Incidents, total outage time, time to acknowledge and to resolve |
| Summary | Words you write; until then, a few sentences by Sentinel |
| Trend | This period beside the ones before it |
| By site, cause, kind of device, severity | As bars, columns or a table |
| List of incidents | In the order of time, the longest first, or the most serious first |
| Availability | Per site or device, a mark for every day, with a goal if you set one |
| Most frequent problems | What happened more than once |
| Planned work | Downtimes |
| Follow-ups | What is still to do, and what got done |

### Covers

Choose the days, the sites, host groups and tags, and what counts as an
incident: the least severity, how long it lasted, only what was down, outside
services, and whether problems in planned downtime count.

### Look

Your organization's name, logo, color, paper and a line at the foot of every
page. The next new report begins with the same look. The logo is the same on
all reports; changing it also needs **Manage settings**.

## Send it on a schedule

1. Open the report under **Saved and scheduled** and choose **Send**.
2. Check **Make it on a schedule** and choose how often, the day, the time
   and the time zone. Days begin and end in that time zone, and all times in
   the report are in it.
3. Choose people, or enter other email addresses, and PDF, Word or both.
   Sentinel needs a mail server (**Admin > Settings**).
4. To write the summary yourself, check **Let me finish it first**. The
   report then waits as a draft, you get an email, and it goes out when you
   press **Make final**.

People who cannot see everything a report is about get none; other addresses
get what you send them. When an email does not go out, Sentinel tries again
for some hours and says so under **Saved and scheduled**. If the server was
off at the time, the report is made when it is back.

## How it counts

- **An incident** is a problem that stands on its own. What was unreachable
  because of it is part of it, not one more.
- An incident belongs to every period in which it was open, with the part of
  its time that lies there. In the list you see all of its time.
- **Total outage time** adds up what was down. A full disk or a slow line is
  an incident, but no outage.
- A month is compared with the one before only if Sentinel was there for all
  of that one.
- **Availability** is the share of the time that devices answered while
  Sentinel watched them, without planned downtime. One that could not be
  reached because of another counts as down. It is rounded down, so 100 %
  means 100 %.
- **Causes** are what people choose on the page of a problem.

## Follow-ups

**Follow-ups** lists what is still to do from all reports, by day. Check one
when it is done, or click it to change it.
