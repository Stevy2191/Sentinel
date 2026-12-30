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

## Example: Fail2ban blocked someone

[Fail2ban](https://github.com/fail2ban/fail2ban) blocks addresses that keep trying wrong passwords, and writes a line for each:

```
2026-12-29 14:25:22,536 fail2ban.actions [4574]: NOTICE  [sshd] Ban 203.0.113.7
```

To hear of each new one:

1. Let the agent read `/var/log`, as [above](#allow-it-on-the-server).
2. Add a **Log file** check to the server, and choose **Add check**:

| Field | Type or choose |
| --- | --- |
| Log file | `/var/log/fail2ban.log` |
| Name | `Fail2ban` |
| Warning when a line has | Nothing |
| Critical when a line has | `] Ban` |
| It stays a problem for | 15 minutes |

The `]` belongs to it. `Ban` alone also finds "Unban", "already banned", and "Restore Ban", which comes for every
blocked address when Fail2ban starts again.

To try it, wait two minutes after adding the check. Then block an address that nobody has, and let it go again. `sshd`
is the name of the jail, the part of Fail2ban that watches SSH:

```
sudo fail2ban-client set sshd banip 203.0.113.5
sudo fail2ban-client set sshd unbanip 203.0.113.5
```

The alert has the line with the address and the jail.

- **Critical or warning?** A new Sentinel sends [alerts](alerts.md#actions-who-is-told-what-and-when) only for High and
  Disaster, and critical is High. With `] Ban` under **Warning**, a ban is only listed under **Monitor > Problems**, unless
  an action of yours is about warnings.
- **Many bans at once** are one problem, not one alert each. It ends 15 minutes after the last ban. A server that
  is open to the internet can have bans all day: use **Warning** there.
- **"There is no such file"?** `sudo fail2ban-client get logtarget` shows where Fail2ban writes. It has to be a file, not
  the journal.

## Good to know

- When a log gets a new name and a new one is begun, as each night with `logrotate`, the agent reads the old one to its end and goes on with the
  new one. After a restart of the agent it goes on where it was.
- One check for each file: add more words to the check that you have.
- With `*` it follows the 20 files that were written last. A server can have 20 of these checks.
- Compressed logs, the journal of systemd and the event log of Windows are not files of this kind.
- "It may be older than this check" means that the agent needs an [update](agents.md).
