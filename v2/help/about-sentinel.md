# About Sentinel, and updates

**Help > About** shows which Sentinel you have, whether there is a newer one,
and where to report a problem.

## Which Sentinel is this?

Sentinel has no version numbers yet. A **build** is known by its time and by the
first letters of its commit, such as `6b89358`. Give those when you ask for help.

**Own build** means that somebody made this Sentinel from its source code instead
of taking the published one. It cannot be compared with that.

## Is there a newer one?

People who may **Manage settings** see this. Sentinel looks once a day, and when
you press **Check now**. When there is a newer build, the page lists what is new.

## Update from this page

Administrators can press **Update Sentinel**. Sentinel makes a backup of
everything, downloads the new version and starts again. The page shows how far it
is and goes on by itself. Nothing is checked while Sentinel restarts, usually under
a minute; agents keep what they measure and send it afterward.

If the new version does not start, the one before is started again. If it
changed the database already, that cannot be: then
[restore the backup](restore.md#go-back-to-the-version-before-an-update).

**No button?** The page then shows a command. Run it once on Sentinel's server:

```
curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy/setup.sh
sudo sh setup.sh --updates on
```

It adds a small service, `sentinel-update`, that can do one thing: update Sentinel.
Sentinel gets no rights on the server. This needs Linux with systemd. `--updates off`
takes it away again. You can always
[update by hand](install-with-docker-compose.md#updates) too.

| The page says | Do this |
| --- | --- |
| There was nothing newer to download | Take `SENTINEL_IMAGE` out of `.env` if it is set there |
| The new version could not be downloaded | Let the server reach `ghcr.io` over HTTPS |
| The folder was not found | You moved it: run the command above in the new folder |
| The service does not answer | `systemctl status sentinel-update.path` on the server, or run the command again |
| The new version did not start | `journalctl -u sentinel-update` on the server shows why |

## What does it ask?

Sentinel asks two public places: `ghcr.io`, where its images are, and
`api.github.com`, for the list of changes. It sends nothing about your
hosts or your settings. As with any web page, they see the internet address the question comes from.

- **Without internet access**, take the tick off **Look for updates once a day**, or
  set [`SENTINEL_UPDATES_LOOK=false`](configuration.md).
- **The last look for a newer version failed:** the line says why. Sentinel tries again after an hour.
  Does a firewall hold back Sentinel's server? Then allow HTTPS to those two names.

## Report a problem

**Report a problem** opens a new issue on GitHub with your build filled in. You need
an account there. Issues are public: leave out names, addresses and passwords.

**Found a security problem?** Use **Report a security problem** instead, so that
nobody can use it before it is fixed.
