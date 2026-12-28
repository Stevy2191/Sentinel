# Containers of Docker

Sentinel can say which containers of a Linux server run, how much they use, and warn
when one is in trouble. This is off until you turn it on.

## Before you turn it on

A program that may talk to Docker can do anything on that server, as root can. The
agent only reads, but its account then has that right. Turn it on where you want to
watch containers, and leave it off elsewhere.

## Turn it on

On the server, with the [agent](install-the-agent.md) installed:

```
sudo sentinel-agent docker on
sudo usermod -aG docker sentinel-agent
sudo systemctl restart sentinel-agent
```

The containers appear on the server's page under **System services** within a minute.

If the server was there before, its **Containers** check is marked **New** under
**Services**, then **Everything it reports**. Choose **Watch** beside it.

## What you see

**System services** on the [server's page](host-page.md) lists each container, those in trouble first:

| Now | Means |
| --- | --- |
| Running | It runs. If it checks its own health, that is good, too |
| Starting | It runs, and its health is not known yet |
| Unhealthy | It runs, but its own health check fails |
| Restarting | It ends and Docker starts it again and again |
| Stopped | It should always run (restart policy `always` or `unless-stopped`) and does not |
| Failed | Docker tried to start it again and gave up (`on-failure`) |
| Ended | It ended, and may: no restart policy says otherwise |
| Paused | Someone paused it |

**CPU** is the share of the whole server. **Restarts** counts how often Docker started
it again since it was made.

With more than 10 containers, the list starts with 10 and **Show all** opens the rest.
Type a part of a name to find one, or choose a **State**; **in trouble** shows only
those that need somebody. Click a column's name to sort by it: one click on **CPU** or
**Memory** puts the highest first. The list of Linux or Windows services works the
same way.

## What it warns about

**Containers** is one check for all of them. It warns when one is unhealthy, restarting,
stopped or failed, and names it.

For one that matters most, choose **Everything it reports** on the server's page and **Watch** beside
its name. That check is critical when the container does not run or is not healthy. Its CPU
and memory can be watched, too.

Containers that only build images are left out. Of more than 100 containers, the first
100 by name are read.

## Turn it off

```
sudo sentinel-agent docker off
sudo gpasswd -d sentinel-agent docker
sudo systemctl restart sentinel-agent
```

## If nothing appears

`sudo journalctl -u sentinel-agent` says **Docker cannot be read** and why. "Permission
denied" means that the second command above is missing, or the restart after it.
