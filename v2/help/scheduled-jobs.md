# Watch a scheduled job

Did last night's backup run, and did it work? Sentinel can say so in two ways:

| The job is | How |
| --- | --- |
| A timer of systemd (Linux) | The [agent](install-the-agent.md) sees it by itself |
| In cron, or a scheduled task of Windows | The job tells Sentinel when it is done, with a [push check](push-checks.md) |

Cron keeps no record of how a run went, and Windows does not show the tasks of others to an
account with few rights, such as the agent's.

## A timer of systemd

1. Open the server under **Monitor > Hosts**, and choose **Services**, then **Add a check**.
2. Choose **Scheduled job**, and then the job. You see how its last run went.
3. To hear of a job that no longer runs, turn on **it has not begun for**, with a little more than the time
   between two runs: 26 hours for a job of each night.
4. Choose **Add check**.

| What | State |
| --- | --- |
| The last run failed | Critical, with the reason if the system knows it |
| Its timer is turned off | Warning |
| It has not begun for longer than you said | Warning |
| The job is not on the server any more | Unknown |

After a server started again, systemd forgets how the runs before that went, and the check says "The last
run worked" or "It has not run yet" until the next one. A timer with `Persistent=true` still knows when it ran.

`systemctl list-timers` on the server lists the same jobs, and `journalctl -u NAME` shows what one said.

## Cron, or a task of Windows

On the same page, choose **Get an address**. Say how often the job runs, and put the command
from [push checks](push-checks.md) behind it. That page has examples for both, also with
how the job went.

## Turn a cron job into a timer

You don't have to. If you like, make two files, here for a script that runs each night at 2:30:

`/etc/systemd/system/backup.service`

```
[Service]
Type=oneshot
ExecStart=/usr/local/bin/backup.sh
```

`/etc/systemd/system/backup.timer`

```
[Timer]
OnCalendar=*-*-* 02:30
Persistent=true

[Install]
WantedBy=timers.target
```

Then `sudo systemctl enable --now backup.timer`, and take the line out of the crontab.
