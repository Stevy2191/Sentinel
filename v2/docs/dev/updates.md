# About page and looking for updates (developer notes)

Code: `sentinel-server/src/updates.rs`, `api/system.rs` (`/system/about`,
`/system/updates/check`), `web/src/pages/About.tsx`, `web/src/about/`.
User-facing: `help/about-sentinel.md`.

- **Which build runs:** `SENTINEL_BUILD` in the image, "commit time". Without it
  (a build of somebody's own) nothing is looked for.
- **Which is the newest:** the annotations `org.opencontainers.image.revision` and
  `.created` on the index of `ghcr.io/stevy2191/sentinel:edge`. The job "Publish" in
  `.github/workflows/v2-image.yml` writes them. The image is asked, not the branch
  `main`: a commit has no image until its build is done, and may never get one.
  Annotations, not the image's own configuration, because the registry answers that
  with a redirect, which `Outbound` does not follow.
- **Newer** goes by the time of the commit. An image without annotations is an
  error that the page shows.
- **What is new:** the last 100 commits up to the newest build, until the one that
  runs. `title` takes task numbers and pull request numbers off. The titles are
  only ever shown as text. Without an answer from GitHub, the update still shows.
- **When:** a minute after the start, then once a day; an hour after a failure. What it found
  is kept in memory only. `SENTINEL_CHECKS=off` never looks by itself.
- **Who:** everybody who is signed in sees the build. Whether there is a newer one
  needs `settings.manage`: it tells who is behind on fixes.
- GitHub allows 60 questions an hour from one address without signing in, so a
  second "Check now" within 20 seconds gets the last answer.

## The button "Update Sentinel"

Code: `backups/update.rs`, `deploy/update.sh`, `setup.sh --updates on|off`,
`web/src/about/UpdateButton.tsx` and `UpdateSteps.tsx`.

Sentinel's container may not touch Docker: whoever has the Docker socket is root on
the host. So the two sides leave each other files in the volume of the backups:

1. `POST /system/update` (Administrator, recent second step) makes a full backup
   with the reason `update`, writes `sentinel.update` in the audit log, and creates
   `update-wanted`.
2. `sentinel-update.path` (systemd, on the host) sees that file and runs
   `/usr/local/lib/sentinel/update.sh` as root. That pulls the image that the Compose
   file names, starts it, and waits until it is healthy.
3. It tells how it goes in `update-status`: `{"state": "...", "at": ...}`. Sentinel puts
   that into words (`tell`); a test holds the words of the two together. That the
   file is there means that the service is set up.

- **Why this is safe:** root reads nothing from that volume; only that
  `update-wanted` exists counts. `update-status` is made elsewhere and moved
  over the name, so a link there is replaced and not followed. Whoever breaks into
  Sentinel can start an update to the published image, and no more. The script lies
  where only root writes. It does run the Compose file in Sentinel's folder, as
  `sudo docker compose` would, so that folder is as good as root.
- **Going back:** the image that runs is tagged `sentinel:before-update` first. When
  the new one ends five times or compose fails, that one is started. After a changed database it
  cannot start either; then the new one stays and the state is `broken`.
- **One backup, not two:** the new version skips its own backup before changing the
  database when a full one with the reason `update` is under an hour old and has the same schema.
- `scripts/try-update.sh` does all this with a real Docker, systemd and a registry of its own;
  `.github/workflows/v2-setup.yml` runs it.

There are no numbered releases yet (phase 4 plan, H8). When there are, the
annotations can carry the number and `edge` becomes a choice.
