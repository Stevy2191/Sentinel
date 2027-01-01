# Media servers

Sentinel reads your media server and tells you more than whether it is up: its database, CPU
and memory, space, errors, playback problems, how many streams there are and how much it
sends. Nothing is installed on it. Silo is the first one it can read.

## Add one

1. Make a key in the media server (see below).
2. In Sentinel, choose **Hosts**, **Add host**, **Media server**.
3. Enter the address as in your browser, and the key. Choose **Connect**.
4. Sentinel says what it found. The checks that fit are chosen already. Choose **Save**.

It becomes a host of its own. If the machine it runs on also has the
[agent](install-the-agent.md), that stays a second host.

## The key for Silo

1. In Silo, open **Admin**, **Sign-in & Security**, **API Keys**.
2. Make a key and limit it to `admin:monitor:read`.
3. Copy it right away. Silo shows it once.

That key can read how Silo is, and change nothing. A key without limits works as well, but
whoever has it can change everything in Silo. Sentinel says so when you use one.

Sentinel stores the key encrypted and never shows it again. When you change the address to
another server, you enter the key again, so that it cannot end up somewhere else.

## Without HTTPS

An address with `http://` works only inside your own network. The key then goes through that
network without encryption, and Sentinel says so. An address on the internet needs
`https://`.

If the media server has a certificate that you made yourself, open **Advanced** and turn off
**Check its certificate**.

## The checks

| Check | When it is a problem |
| --- | --- |
| Silo answers | Critical when it does not, or when it refuses the key. Everything below waits for it, so a media server that is down is one problem |
| Database and Redis | Critical when one of them stopped. It says which |
| Media server CPU | Warning at 90 % for 30 minutes. Converting a film uses a lot, and that is normal |
| Media server memory | Warning at 90 %, critical at 97 %, for 10 minutes |
| Space, one for the media and one for converting | Warning at 90 %, critical at 97 %. Also when it will be full in 7 days (warning) or 2 days (critical) at the pace of the last week |
| Errors | Warning at 10 in the last 24 hours |
| Playback problems | Warning at 1, today or yesterday: something did not start, or stopped again and again |
| Node, one for each | Critical when a server that converts for Silo stopped |
| Media server restarted | Information when it started again. Not chosen at first |
| Restart needed | Warning when changed settings wait for a restart. Not chosen at first |

Streams, converted streams, bandwidth and the titles of each library always have a graph on
the host's page.

To change when a check warns, open it, choose **Edit** and fill in **When it is a problem**.

## Its page

**Overview** of the host has it all on one page: how many streams there are and how many of
them are converted, how much it sends, CPU and memory, how long it is up, a day of streams
and bandwidth, the titles of each library, the space, and how its parts are. What your media
server does not report is left out.

When it stops answering, the page says how old the values are. If the host has the agent
too, the media server has a tab of its own next to the overview of the machine.

**Sent in the last minute** is often 0 while someone watches. Players fetch a part of the film
ahead, or all of it, play from that, and ask for more later. The 5 minute average and the
graph **Bandwidth sent** show it better.

**Log, 24 h** counts the errors and warnings in the media server's own log. Choose one to
read them there; you sign in to the media server, not to Sentinel. Sentinel cannot show them
itself, since a key that is limited to `admin:monitor:read` may not read the log.

**All data** has every value, and lets you add checks that you did not choose at first.

## Who watches what

**Now playing**, **Last watched** and the tab **Watch history** show who watches what, on
which app, and whether the media server converts it. Only people with the permission **See
who watches what** see them. At first that is only Administrators; give it to others in
[Users and roles](users-and-roles.md).

Sentinel asks the media server at the moment you look. It keeps none of it, and no alert
ever says it.

## When it does not work

| It says | Do this |
| --- | --- |
| It refused the key | The key was deleted or has expired, or was not copied completely. Make a new one. For a server that you added before, open the check **Silo answers**, choose **Edit** and enter it there |
| The key may not read how it is | Limit the key to `admin:monitor:read`, and to nothing else |
| Something answers there, but it is not Silo | Check the address and the port. Behind a reverse proxy, use the address that you open in your browser |
| It did not say a part | This version of Silo has it no more, or not yet. The rest works |
