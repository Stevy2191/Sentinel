# Agents

**Hosts > Agents** shows the agent of each server: whether it reports, its version, and
what it uses itself. To put one on a server, see
[Install the agent](install-the-agent.md).

## Waiting for approval

An agent that brings a valid install token is let in at once. It joins the host that has
its name and address, or becomes a new one. Any other one waits here,
and nothing it sends is kept.

| It says | What it means |
| --- | --- |
| No install token, Token not known, Token expired, Token used up, Token taken back | It has no token that still works |
| Other network | The token may not be used from its address |
| Same name, Same address | A host with this name or this address exists, and nothing else shows that it is the same server |
| Host has an agent | That host has an agent that still reports. A server that you installed again waits only until the old agent is silent, then it takes its host back by itself |
| Copy of a server | It was cloned from a server with the agent in it. The original goes on as before; approve the copy as a new host |
| Another host | The token was made for one host and used on another |
| Fits several hosts | More than one host has its address or name |
| Copied machine | Two servers use one key, such as a container that was cloned with the agent in it. Each makes a new key; approve both |

When it looks like a host that is there, choose **Same server** or **New server**. As the
same server it joins that host, which keeps its history, checks and settings. Otherwise
**Approve** asks which host it is: one that is there, or a new one. If that host has an
agent already, the new one replaces it. **Reject** turns it away for good; to let it in
later, install it again with a new token.

Approve only servers that you know. Both ask for your second step.

## The address of a server

A server without an address gets the one that its agent uses to reach Sentinel. An address
that you wrote stays, and one that changes later is not followed: change it with **Edit**.

A new server that Sentinel can reach directly is also pinged. When the agent comes through
a reverse proxy, Sentinel cannot be sure that the address is the same server, and only goes
by the agent's reports. To have it pinged, open the server, choose **Edit** and set the
host check to **Ping**.

The list shows the address that the server itself has. Servers behind one router all connect
from the same address; hold the mouse over an address to see that one.

## How the others are

| State | What it means |
| --- | --- |
| Reports | All is well |
| Silent | Nothing came for 90 seconds or longer. The host has a problem that says so |
| Needs a new key | It makes one, and then waits for approval |
| Removed | Someone removed or rejected it, or a newer agent replaced it. Sentinel refuses what it sends |

**Own CPU** and **Own memory** are what the agent itself uses. It stays under 2 % of the
CPU and 64 MB.

## Update the agents

A new version of Sentinel often brings a new agent. The list then says **Update** beside
the version. **Update 5 agents** at the top updates all that Sentinel can update by itself;
**More > Update** only one. It asks for your second step.

One goes first. When it reports again, the others follow. Only the agent starts again, not
the server. If the new agent does not reach Sentinel within 5 minutes, the old one comes
back, and the list says **Update failed**; hold the mouse over it to see why. If the
first one fails, the others are left alone.

Agents that were installed before Sentinel could update them need the install command on
the server once more, without the token (see
[Install the agent](install-the-agent.md#update-it)).

A server only takes an agent that is signed with the key of Sentinel's releases. That key is
not on your Sentinel, so whoever breaks in there cannot send other software to your servers.
An image of Sentinel that you built yourself is not signed.

To refuse updates from Sentinel on one Linux server:

```
sudo systemctl mask --now sentinel-agent-update.path
```

On a Windows server, in a PowerShell that was opened as an administrator (the install
command turns it on again):

```
Set-Service SentinelAgentUpdate -StartupType Disabled
```

## Remove an agent

**More > Remove the agent**, here or on the page of the host. Sentinel refuses everything it sends
from then on, and deletes the checks that came from it. The host, its history and its other
checks stay. A host that only the agent watched is pinged from then on, if it answers.
Uninstall the agent on the server too; the window shows how.

To use it again, install it with a new token.

## Give it a new key

**More > New key**: when someone may have copied its key. The agent makes a new one and
waits for your approval.

Both are written to the [audit log](audit-log.md).
