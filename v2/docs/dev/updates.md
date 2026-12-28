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

There are no numbered releases yet (phase 4 plan, H8). When there are, the
annotations can carry the number and `edge` becomes a choice.
