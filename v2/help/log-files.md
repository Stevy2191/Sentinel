# Watch a log file

Sentinel can warn you when a line with certain words appears in a log. A server with the
[agent](install-the-agent.md) searches its own files, and sends only the lines that it finds.

## Allow it on the server

Logs can hold names, addresses and sometimes passwords. So the agent reads none until you allow a folder **on the
server itself**. Nobody can do that from Sentinel.

On Linux:

```
sudo sentinel-agent logs allow /var/log
sudo usermod -aG adm sentinel-agent
sudo systemctl restart sentinel-agent
```

The second line gives the agent the right to read `/var/log` on Debian and Ubuntu. On other systems, or for another
folder, use this in its place:

```
sudo setfacl -R -m u:sentinel-agent:rX /srv/app/logs
sudo setfacl -R -d -m u:sentinel-agent:rX /srv/app/logs
```

On Windows, in PowerShell as administrator:

```
& 'C:\Program Files\Sentinel Agent\sentinel-agent.exe' logs allow 'D:\App\Logs'
icacls 'D:\App\Logs' /grant 'NT SERVICE\SentinelAgent:(OI)(CI)RX'
Restart-Service SentinelAgent
```

The folders inside it are allowed too. `logs deny` with the same folder takes it back.

## Add the check

1. Open the server under **Monitor > Hosts**, and choose **Services**, then **Add a check**.
2. Choose **Log file**, and type the whole path. A log with the date in its name: `/srv/app/logs/app-*.log`.
3. Type the words to look for, one in each row. Capital letters do not matter, and `*` stands for anything.
4. Choose **Add check**.

| Row | Finds |
| --- | --- |
| `error` | Every line with "error", "Error" or "errors" in it |
| `time*out` | "timeout", "time out", "timed out" |
| `disk * full` | "disk /srv is full" |

Is there a harmless line with the same word? Type a part of it under **But not when it also has**.

## When it is a problem

| What | State |
| --- | --- |
| A new line has one of your words | Warning, or critical if you typed it there |
| No such line for an hour, or as long as you chose | OK again |
| There is no such file, or the agent may not read it | Unknown |

The check shows the last line that was found, marked with `>`, and up to two lines before and after it. They are in
alerts too. Whoever can see the server in Sentinel can read them, so choose words that do not find passwords.

The agent looks once a minute. Only what is written after you add the check counts. The check has a graph of how many lines were found.

## Good to know

- When a log gets a new name and a new one is begun, as each night with `logrotate`, the agent reads the old one to its end and goes on with the
  new one. After a restart of the agent it goes on where it was.
- One check for each file: add more words to the check that you have.
- With `*` it follows the 20 files that were written last. A server can have 20 of these checks.
- Compressed logs, the journal of systemd and the event log of Windows are not files of this kind.
- "It may be older than this check" means that the agent needs an [update](agents.md).
