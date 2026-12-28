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
To install it, see [Updates](install-with-docker-compose.md#updates).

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
