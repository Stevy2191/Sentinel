# Web app (developer notes)

Code: `v2/web`. React 18, TypeScript, Vite, Tailwind, react-router 7,
TanStack Query. User-facing: `v2/help/getting-around.md`.

## Running it

```
./scripts/demo.sh                         # server + demo data on http://127.0.0.1:3199
cd web && SENTINEL_DEV_SERVER=http://127.0.0.1:3199 npm run dev
```

`demo.sh` uses a throwaway TimescaleDB container and `SENTINEL_CHECKS=off`,
so the made-up hosts are never probed. Sign-in details are written to
`web/e2e/.state/demo.json`. The demo data is `web/e2e/seed.ts`; it goes
through the API, so it also exercises it. Add to it what a new page needs.

The README's screenshots (`docs/screenshots`) are taken from this demo at
1440 x 900, scale 2. Pages that are not built yet are design previews in
`docs/screenshots/previews`; when one is built, take a real screenshot, move
it to the README's Screenshots table and delete the preview.

## Checks

```
cd web && npx tsc --noEmit && npx eslint src build e2e site --max-warnings 0 && npx vitest run
npx vite build && npx playwright test     # starts demo.sh itself
```

`sign-in-motion.spec.ts`, `scrollbars.spec.ts` and `column-widths.spec.ts` also run in Firefox, so install both browsers:
`npx playwright install chromium-headless-shell firefox`.

Unit tests (`src/**/*.test.ts`) are for logic; each page gets a Playwright
smoke test in `e2e/`. Tests start signed in as the demo admin; use
`test.use({ storageState: { cookies: [], origins: [] } })` to start signed
out. Import `test` from `e2e/test.ts`: tests share one user, and it keeps
each test's preferences to itself. An authenticator code works only once per 30 seconds, so tests that
sign in should use their own user or a recovery code.

## Where things are

| Path | What |
| --- | --- |
| `src/app/pages.ts` | Every page: path, title, sidebar group, Help article, permission (or `admin: true` for administrators only). Add a page here and give it `load: () => import(...)` |
| `src/app/` | Shell, sidebar, top bar, user menu, `PageHeader` |
| `src/app/SubMenu.tsx` | The menu of a page that has pages of its own (Network tools, Thresholds and settings). Always this one: groups with an icon, folded and remembered as in the sidebar; both draw `MenuGroup` |
| `src/api/client.ts` | `api(method, path, body)`; every failure is an `ApiError` with the server's reason |
| `src/api/query-client.ts` | The query cache. A 401 anywhere re-checks the session, and `SessionGate` sends the user to sign in |
| `src/auth/session.ts` | `useMe`, `can(me, permission)`, `mayOpen(me, page)`, `useSignOut`, `safeNext` |
| `src/auth/` | Also the pieces of the pages without the sidebar: `AuthLayout`, `SecondStepSetup`, `RecoveryCodes`, `NewPassword`, `useLinkToken`, and `webauthn.ts` for passkeys |
| `src/prefs/` | Per-user preferences (`usePrefs`), kept on the server and loaded with `/auth/me`. `update` shows a change at once; `save` is for forms |
| `src/time/` | `<Time at=…>` and `useTimeZone` |
| `src/host/` | A host's and a service's page: tabs, dialogs, quick actions, history: see [host-pages.md](host-pages.md) |
| `src/update/` | "Sentinel was updated. Reload": see [live-and-lists.md](live-and-lists.md#after-an-update) |
| `src/live/`, `src/list/`, `src/status/` | Live updates, server-paged lists, state badges and small graphs: see [live-and-lists.md](live-and-lists.md) |
| `src/feedback/` | `FormError` (what the server refused, minus reasons shown at a field; use with `fieldError`), `Loading`, `ErrorState`, `EmptyState`, `UnsavedGuard`, the jokes |
| `src/help/`, `build/help*.ts` | The Help wiki (below) |
| `src/ui/` | The kit: buttons, fields, table, tabs, modal, toasts |

## Signing in and setup

`/login`, `/setup`, `/invite`, `/reset-password` and `/forgot-password` sit
outside `SessionGate`; `/new-password` is inside it, and the gate sends
anyone with `must_change_password` there. `/login` moves through its steps
without changing the address, because the half-signed-in session is only
good for the second step. An unfinished setup (`GET /setup` says
`continue`) resumes at step 2 after the admin signs in.

- `AuthLayout` draws `CircuitBackground` behind the card: faint lines that
  carry shimmering orbs to it, and the name as a ghost. The lines are data in
  `circuit.ts`, the motion is CSS only (`circuit.css`, no timers), and it
  stands still under `prefers-reduced-motion`. First-run setup keeps a plain
  background.
- `WatchingEye` is the logo above that card, with burning fire and an eye
  that follows the orbs: its 16 s round in `watching-eye.css` is timed to
  `SIGNALS`, so change them together. The fire is a strip of 30 pictures, not
  a live SVG filter, which would cost phones far more. After a logo change,
  redraw the three `public/eye-*.webp` with `node scripts/watching-eye.mjs`.
  What it does when people type, sign in, poke it or stay away is in
  `eye-moods.ts` (the setting `look.eye`, apart from Jokes, turns the whole eye off; `GET /auth/options` tells). It never
  reads a password, looks the same for every refused sign-in, and nothing
  waits for it.
- `EyeLogo` is the same eye at the top left of every page. It is there all
  day, so `calm-eye.ts` moves it 8 times a second with a timer instead of CSS
  animations, and not at all in a hidden tab. TV mode shows it still.
- The icon on a phone's home screen comes from `public/app.webmanifest`
  (Android) and `public/apple-touch-icon.png` (iPhone, iPad). After a logo
  change, redraw them with `node scripts/app-icons.mjs`. `display` is
  `browser`: the icon opens Sentinel in the browser, not as an app of its own.
- Tokens in emailed links are after the `#`, so they never reach a server
  log; `useLinkToken` reads one and removes it from the address.
- The QR code is drawn in the page (`uqr`, SVG): the secret never leaves it.
- Passkey tests use Chromium's virtual authenticator, at `localhost`
  (passkeys do not work at an IP address). First-run setup works once per
  database, so Playwright starts a second, empty server on port 3198.

## Rules

- Load data with `useQuery` and pass its `signal` on. Show `ErrorState`
  with `onRetry` on failure (404 and 403 offer no retry) and `EmptyState`
  when there is nothing.
- Every form has `<UnsavedGuard dirty={…} />`. Never `window.confirm`.
- Show every time with `<Time>`; never format dates in a page.
- `can()` and `mayOpen()` only hide things. The server enforces permissions.
- After sign-in, only follow `safeNext(next)`; it refuses other sites.
- The CSP has no `'unsafe-inline'` and no `data:` fonts, which is why Vite
  inlines nothing (`assetsInlineLimit: 0`). A smoke test fails on any
  console error, CSP violations included.
- The Back button (`src/app/BackButton.tsx`) is in the top bar of every page
  without a `group` in `pages.ts`; don't add one to a page. It goes back in
  the browser's history to where the page was first opened since the last menu
  page (`trail.ts`), or, without one, to the parent from `useCrumb` or
  `pages.ts`. So what Back should bring
  back (a tab, filters) belongs in the address, with `replace: true`.
  `src/app/scroll-memory.ts` brings back how far the page and the lists in it
  were scrolled.
- A list that is all in the page is sorted, searched, filtered and grouped with
  `list/use-sifted.ts` and `list/SiftBar.tsx`: give each column a `value`, and name
  the facets. The inbox of Discovery is the example. A list that the server pages
  (Hosts, the audit log) asks the server instead, with `sort` and `dir`
  (`api::sorting` checks them against the store's list of columns).
- Every new list sorts by its headings and is searched and filtered; short
  tables in dialogs and cards need not be. For a `ui/Table`, `list/SiftedTable.tsx`
  is all of it: `facets`, `search` (or `fits`, when a text means more than its
  letters, as an address does for a subnet) and `usual`, its order before anyone
  clicks. `SiftedView` takes the `useSifted` of a page that also needs
  `list.matching`: exports and buttons for the whole list act only on what shows.
  A tab or another parameter of the page changes with `withParam`, which keeps
  the filters.
  Change a tab with `flushSync: true`: otherwise a search typed just before is still due
  while the new tab is not drawn yet, and undoes the change.
- `useFolders` gives folders by path (`byPath`): never sort them again in a menu.
- To choose a folder, use `folders/FolderPicker.tsx`, never a `Select` of all
  folders: it asks for the site first, then for a folder there. `bare` is its form
  for the row of a table, `none` the choice of no folder, `allow` leaves folders out.
- On a phone (under 768 px, `useNarrow`, Tailwind's `md:`) only the page
  scrolls, never a box in it. So write a list's height limit as
  `md:max-h-…` and a page's as `md:h-full`, or use `ScrollBox`, which ends a
  long list in "Show all" there. Pickers above what they pick for, such as the
  device list on Graphs, are the exception. Rows become cards: `DataTable` and
  `ui/Table` do it themselves; a hand-written `<table>` gets the class `stack`
  (`theme.css`) and `data-h` with the column's name on its cells.
  `e2e/phone.spec.ts` checks every page in its list for this.
- The look (since 2026-12-30): neutral charcoal, one ice-blue accent, Geist.
  Color means trouble. A state that needs nobody is plain words (`quiet` in
  `TONES`), trouble gets a filled badge, and a chosen button is `bg-raised`,
  not the accent. A card is `rounded-lg bg-surface light-edge`: no outline in
  the dark theme, a thin one in the light. Only what floats (dialogs, menus,
  tips) has a border. Names that are links (`text-brand font-medium`) are
  drawn in the text color by `theme.css`. States are written out: "Critical",
  never "CRIT".
- Scrollbars are styled once, in `src/theme/theme.css` (`--scroll`), for every
  box. Don't style them in a component.
- Jokes go in `src/feedback/fun.ts` and respect `useFun()`. A line for a page
  goes in `PAGE_LINES` (by path; `PageHeader` shows it), one for an empty list
  in the `joke` of `EmptyState`. Name each new kind in `help/easter-eggs.md`.
  Articles in the group "Hidden" of `help/index.json` are found only by search,
  and only with jokes on. The browser tests run with jokes off (`e2e/test.ts`).

## Search

`search/GlobalSearch.tsx` is the button in the top bar and the `/` and
Ctrl K shortcuts; `SearchDialog.tsx` is a combobox over one flat list of
hits. Hosts and services come from the status lists (`q`), so scopes and
what matches are the server's. Folders, pages (`search.ts`) and Help are
searched in the browser. Enter waits for the answer to what was typed.

## Help wiki

Articles are the Markdown files in `v2/help/`, built into the app: a Vite
plugin (`build/help-plugin.ts`) parses them into `virtual:help`, which loads
the first time someone opens Help. No server or internet is involved.

To add an article: write `v2/help/<name>.md` (starting with `# Title`; the
first paragraph becomes its summary) and list it in `v2/help/index.json`
under a group as `how-to` or `reference`. Link to other articles as
`[text](name.md#heading)`; the ids are GitHub's, so links work there too.
Raw HTML is shown as text.

The build stops, listing every problem, when

- an article is missing from `index.json`, or listed without a file;
- a link points to an article or heading that does not exist;
- a page's `help:` (or an `article="..."` prop) names a missing article.

`?` opens `HelpPanel` with the page's article beside the page. Search
(`src/help/search.ts`, MiniSearch) ranks title, heading, then text, allows
typos, and has a short list of synonyms (`ALSO`) for words people use that
the articles do not. Its tests run over the real articles.

## Panels and secrets

- `Popover` draws its panel in the browser's top layer (`showPopover`), placed
  beside its button, so a dialog or a scrolling list never cuts it off. Escape
  closes the panel only, not the dialog around it.
- `PasswordInput` with `autoComplete="off"` is for the secrets of other things:
  SNMP communities, tokens, mail passwords. It is a text field drawn as dots,
  so a password manager does not offer to save the secret over the person's
  password for Sentinel. Only a person's own password is a real password field.
- `useDetect` asks a device what it is, for Add host and for a host's page.
  What answered stays when the folder changes; Add host asks by itself on
  **Save** when nobody has.
