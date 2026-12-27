# What Sentinel checks on a server

A server with the [agent](install-the-agent.md) gets its checks by itself, with its
first report. You can change or delete each one, and add more.

## The checks it starts with

| Check | When it is a problem |
| --- | --- |
| Agent reports | Critical when nothing came for 90 seconds or longer. Everything below waits for it, so a silent server is one problem |
| CPU | Warning at 90 %, critical at 98 %, for 15 minutes |
| Memory | Warning at 90 %, critical at 97 %, for 10 minutes. What the system keeps only to be faster does not count |
| Storage, one for each file system | Warning at 85 %, critical at 95 %. Also when it will be full in 7 days (warning) or 2 days (critical) at the pace of the last week |
| File count, one for each file system (Linux) | How much of the largest possible number of files (inodes) is used. Warning at 90 %, critical at 97 %. A disk full of tiny files has space left and still takes no new file |
| Restarted | Information for 15 minutes after the server started again. Nobody gets a message unless you change your alerts |
| Clock | Warning when it is 30 seconds off, critical at 4 minutes. Sign-ins begin to fail at 5 |

Disks that come and go, such as USB sticks and network shares, are left out.

## Change when it warns

Open the check, choose **Edit** and fill in **When it is a problem**. For many servers
at once, use a [folder or a rule](thresholds-and-settings.md).

A check that you delete does not come back by itself.

## Watch more

**All data** on the host's page has everything the agent reports: swap or page file, load (Linux), how
busy each disk is, network traffic and errors, processes. **Watch** adds a check.

## When a disk is added or removed

- **A new one** is marked **New** under **All data**. Watch it, or ignore it.
- **One that is gone** closes its problem, and "Agent reports" warns that it is not
  there any more. Delete its check, or leave it for when the disk is back.

## A server that is also read over SNMP

Both can stay. When a check with the same name is there already, the agent's has
"(agent)" behind its name. Delete the one you do not need.
