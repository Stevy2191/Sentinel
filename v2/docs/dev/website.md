# Public website (developer notes)

https://stevy2191.github.io/Sentinel/ : a home page, and the Help articles
as a wiki with a search. Code: `v2/web/site`. It is plain HTML with a little
TypeScript, built by Vite; no React and no server.

## Running it

```
cd web
npm run site                 # builds dist-site/
npm run site:preview         # http://127.0.0.1:3198/Sentinel/
npx playwright test --config site/playwright.config.ts
```

There is no page that reloads while you type: the wiki's pages exist only in
a build.

## Where things are

| File | What |
| --- | --- |
| `index.html`, `home.css`, `home.ts` | The home page |
| `landscape.ts` | Draws the mountains, the tower and the town as SVG, in the window's own pixels |
| `town.ts` | Which building hangs on which, and what an outage sends. The rules are those of [one-outage-one-alert.md](one-outage-one-alert.md) |
| `units.ts` | "What it watches", with its drawings |
| `wiki.html`, `wiki.css`, `wiki.ts` | The frame of every page of the wiki. `{{name}}` is a blank |
| `pages.ts` | Fills that frame: articles, list of all articles, "not found", sitemap |
| `plugin.ts` | The part of the build that reads `v2/help` and writes the pages |
| `search.ts` | The search field |

The articles go through `build/help.ts` and the search is
`src/help/search.ts`, both the web app's own, so an article looks for the
same things and a broken link fails both builds. Only the links between
articles change, from `/help/name` to `/Sentinel/wiki/name/`. The group
"Hidden" (the jokes) is found by the search and listed nowhere, as in the app.

The screenshots are those of the README (`docs/screenshots`), so new ones
show up here too. The fire and the iris in `site/img` come from the logo:
`node scripts/watching-eye.mjs --site`. `preview.jpg` is what chat apps show
beside a link.

## Publishing

`.github/workflows/website.yml` builds and tests the site for every pull
request that touches it, and publishes it from `main`. An article that
changes on `main` is on the website a few minutes later. In the repository,
**Settings > Pages > Source** has to be **GitHub Actions**.

For an own domain, set it in **Settings > Pages** and give the build step
`SITE_BASE=/` and `SITE_ORIGIN=https://that.domain`. The tests expect the
folder `/Sentinel/`, so change `baseURL` and the link test with it.

## Rules

- Everything here is public: only made-up names and addresses, as in the
  screenshots.
- The home page says only what works today. What changes there with a
  feature: `units.ts`, the alert channels, the note that Sentinel is still
  being built, and the size of machine it needs.
- The page asks no other server for anything: fonts and pictures are its
  own, and its security policy (`Content-Security-Policy` in both HTML
  files) refuses the rest.
