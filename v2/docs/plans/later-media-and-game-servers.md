# Later: media and game servers

**Not part of phase 5.** The owner wanted this after Sentinel 2 became the main
Sentinel, and gave the go on 2026-12-29. The page designs are approved. Migrations are
0240 to 0249. Order: Silo, Jellyfin, Emby, Plex,
Audiobookshelf, Navidrome, game servers. Media automation (Sonarr, Radarr, Prowlarr,
Seerr) has no tasks yet.

## Tasks

Asked for by the owner on 2026-12-27: everything a media server can say about
itself, as with a server that has the agent, not only up or down. How it works is
under "How it works" below. Nothing is installed on them.

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| L1 | Spike on real servers, findings in `v2/spikes/README.md`: what Silo, Jellyfin and Plex answer, with which key and from which version; what stays closed to Silo's monitoring permission; recorded answers for tests, scrubbed | none | S | done for Silo, also with somebody watching (2026-12-29); open: Plex with a token and a transcode |
| L2 | Base: a media server as a collector (one poll, many results), its key as a sealed secret of its own check, addresses without HTTPS (see below), one set of values for all of them, limits on what is read; `v2/docs/dev/media-servers.md` | L1, phase 3 B1, B3 | M | done |
| L3 | Silo | L2 | M | done (the pages are L10) |
| L4 | Jellyfin | L2 | S | todo |
| L5 | Plex | L2 | S | todo |
| L6 | Game server check: Steam's server query over UDP, straight to the server and without a Steam key. Up or down, answer time, name, map, players and the limit, players as a graph. Tries the usual other ports when the given one is silent. Option: Steam lists it, which needs a key | none | S | todo |
| L7 | Emby (owner, 2026-12-27) | L4 | S | todo |
| L8 | Audiobookshelf (owner, 2026-12-27) | L2 | S | todo |
| L9 | Navidrome (owner, 2026-12-27) | L2 | S | todo |
| L10 | Pages. Host page for a media server: who is watching, bandwidth, library totals, space, health, tasks, errors; only what this one reports. Hosts > Add host has Media server and Game server as choices of their own; a game server is not a media server (owner, 2026-12-27) | L3 for a first version; L4 to L9 to finish | M | in progress; done: Add a media server, its page without who is watching |

Help articles with them: `media-servers.md` and `game-servers.md`, on making the key in
each, what is read and what is not.

## Page designs

Approved by the owner on 2026-12-27, in `v2/docs/mockups/later/`:
[Add host](../mockups/later/add-host.png), [Add a media server](../mockups/later/add-media-server.png),
[a media server's page](../mockups/later/media-server.png),
[Add a game server](../mockups/later/add-game-server.png).

## How it works

What each can report, tried on test servers on 2026-12-27; how is in
`v2/spikes/README.md` (L1). Silo's column is for the read-only key.

| | Silo | Jellyfin | Plex |
| --- | --- | --- | --- |
| Who is watching | Yes | Yes | Yes |
| Transcodes, bandwidth per stream | Yes (fields seen, not tried) | Yes | Yes (documented, not tried) |
| Bandwidth sent, over time | Yes | No | With Plex Pass |
| Playback history | Yes | No | Yes |
| Library totals | Titles per library; files and size by adding up the pages | Films, shows, episodes | Number and size per library |
| Disk space | Yes | Free and used per library | No |
| CPU and memory | Yes | No | With Plex Pass |
| Tasks and scans | Full key only | Yes | Yes |
| Errors | Number in 24 hours | Activity log | No |
| Version | Yes, as a commit | Yes | Yes, and a waiting update |
| Uptime, database health | Yes | No | No |

- **Silo** ([siloserver.org](https://siloserver.org/)) has a permission for keys made for
  this, [`admin:monitor:read`](https://github.com/Silo-Server/silo-server/pull/3182):
  read only, and without paths, logs and settings. Start with that one; a full
  administrator's key can also change things. Current versions let a person choose
  it on the page where the key is made, although Silo's documentation still says that
  only the API can; the Help article shows where. It is a pre-release:
  a field that is gone gives "not reported", never an error for the whole server.
- **Jellyfin and Plex:** a Jellyfin key can change everything (tried), and for Plex no
  read-only token was found. The page says so where the key is entered, and Sentinel
  only ever sends requests that read.
- **Emby, Audiobookshelf and Navidrome** answered on empty test servers. Emby is asked
  nearly the same questions as Jellyfin. Navidrome gives its totals and last scan only
  when its metrics are turned on. Not tried with somebody listening.
- **Sonarr, Radarr, Prowlarr and Seerr** are not media servers, and come later still
  (owner, 2026-12-27). They get a choice of their own then. The key of the first three can
  change everything (tried), and Seerr's key acts as its administrator (its code).
  Seerr answers only its version until it is set up.
- **What a service does not report comes from the agent** on the same machine (D1). They
  are one host when a person says so; an address alone does not prove it.
- **HTTPS.** Website checks refuse to send a password without it, and media servers at
  home often have none. So `http://` is allowed for private addresses only, and the
  page says that the key goes in the open. The owner was asked on 2026-12-29.
- **Who watches what is private.** Names, titles and addresses of viewers are for people
  with a permission, never in alerts. L2 keeps none of them; the page (L10) asks the
  media server when somebody looks.
- **Game servers, next to Uptime Kuma** (its code, commit 45eaf9d). It has two checks:
  "Steam Game Server" looks the public address up in Steam's list, with a Steam key,
  and "GameDig" asks the server itself. Both keep only up or down, the name and the
  time. We ask the server itself, and keep players and map too.
- **Games that do not answer Steam's query**, Minecraft for one, are not in this plan.
