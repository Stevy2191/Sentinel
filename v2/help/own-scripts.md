# Check anything with your own script

A script on a server with the [agent](install-the-agent.md) can check whatever Sentinel does not know: the age of a
backup, a queue, a license. Each line that it prints becomes a check.

## Your first script

On Linux, as root:

```
cat > /etc/sentinel-agent/checks/people.sh <<'END'
#!/bin/sh
n=$(who | wc -l)
echo "0 \"People signed in\" people=$n $n people are signed in"
END
chmod 755 /etc/sentinel-agent/checks/people.sh
```

On Windows, save this as `space.ps1` in `C:\ProgramData\Sentinel Agent\checks`, as administrator:

```
$n = (Get-ChildItem 'D:\Queue').Count
"P `"Files in the queue`" files=$n;100;500 $n files are waiting"
```

Then, in Sentinel:

1. Open the server under **Monitor > Hosts**, and choose **Services**, then **Add a check**.
2. Choose **Your own script**. What your script says is listed there within two minutes.
3. Check the ones to watch, and choose **Add check**.

## What a line looks like

```
0 "Backup age" hours=7 The last backup is 7 hours old
```

| Part | What it is |
| --- | --- |
| `0` | `0` OK, `1` warning, `2` critical, `3` unknown, or `P` (see below) |
| `"Backup age"` | The name of the check. Always the same one, and only once on a server. Quotes are needed when it has a space |
| `hours=7` | A number for a graph, with a unit if you like: `size=12.5GB`. Several with a bar between them: `hours=7\|size=12.5GB`. A `-` when there are none |
| The rest | What people read in Sentinel and in alerts. `\n` begins a new line |

With `P` Sentinel compares the numbers itself. Write from when on it is a warning, and from when on it is critical:

| Number | Warning | Critical |
| --- | --- | --- |
| `files=42;100;500` | From 100 | From 500 |
| `degrees=21;10:30;5:40` | Below 10, and from 30 | Below 5, and from 40 |
| `files=42;;500` | Never | From 500 |

The local checks of Checkmk look the same, so you can bring those along.

## How often

Every script runs once a minute. For one that takes long, make a folder inside `checks` whose name is a number of
seconds: what is in `checks/3600` runs once an hour.

## What a script may do

- It runs as the agent's own account, which has few rights: `sentinel-agent` on Linux, `NT SERVICE\SentinelAgent` on
  Windows. It cannot use `sudo`, and on Linux it cannot write outside of its own `/tmp`. For more, let a job of root write a
  file, and let your script read that.
- After 30 seconds it is stopped, with everything that it started.
- On Linux it has 128 MB of memory together with the agent. Programs that make code while they run, such as Java
  and Node.js, do not start.
- One server can have 100 scripts and 200 of these checks.

## Who can add one

Only an administrator of the server. Sentinel cannot put a script there, change one, or say what to run. On Linux the
agent refuses a script that somebody other than root could change:

```
sudo chown root: /etc/sentinel-agent/checks/people.sh
sudo chmod 755 /etc/sentinel-agent/checks/people.sh
```

## When something is wrong

- **Your own script** in Sentinel names each script that did not work, and says why.
- It is not there at all? On Linux it must be executable (`chmod 755`). On Windows its name must end in `.ps1`, `.bat`,
  `.cmd` or `.exe`.
- A check is **Unknown** when no script prints its name any more.
- To be told when a script itself stops working, choose **Everything it reports** on the server's page and **Watch**
  beside its name.
- No folder `checks`? The agent needs an [update](agents.md).
- Removing the agent on Debian and Ubuntu with `apt purge` also removes the folder with your scripts.
