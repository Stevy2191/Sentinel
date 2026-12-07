# Sentinel UI Design Mockups Plan

> **For agentic workers:** Use superpowers:executing-plans. This plan produces **design mockups for the owner to review**. It is not the UI. **Write no code in `web/` and no frontend build setup.** The UI implementation plan is written only after the owner approves the mockups.

> **Status: DRAFT. Do not start until the owner approves the spec.**

**Goal:** Static, clickable HTML/CSS mockups of every v1 screen, filled with realistic fake data, so the owner can see and approve the redesign before any UI is built.

**Architecture:** Plain HTML files with one shared CSS file and no build step, in `design/mockups/`. Pages link to each other so the flow can be clicked through. Each page opens straight from disk in a browser (`file://`).

**Tech Stack:** HTML, CSS (custom properties for theme tokens), and minimal vanilla JS only for the theme toggle and the open/close states of menus and drawers. No frameworks, no CDN, no web fonts (system font stack).

**Spec:** `docs/superpowers/specs/2026-12-06-rust-rewrite-design.md`, §11 for the design principles and §§6–10 for what each screen must show.

## Global Constraints

- Fake data only: made-up names (`plex.home.example`, `nas-01`, `core-switch`), `*.example` domains and RFC 1918 or 192.0.2.x addresses. Nothing from a real network.
- The data must feel like a real homelab with **~150 monitors** on the overview: a mix of every kind, 6–8 groups, 2 down (one of them the parent of 4 suppressed children), 3 warnings (cert, domain, packet loss) and 1 in maintenance. Generate the rows with a small inline script from a fixed seed so every page shows the same data.
- Status is never shown by colour alone: there is always an icon or a word too. Body text contrast is at least 4.5:1 in both themes.
- Must be readable at 1280px and 390px (phone) widths. The phone layout matters most for the incident page, because that's where an alert link lands.
- Commit everything on `rewrite/rust` under `design/`. Plain commit messages.

## Review Focus

1. **The overview with 150 monitors and 2 outages:** what's broken must be readable in under 3 seconds without scrolling.
2. **An alert link opened on a phone:** the incident page must answer what failed, the exact error, since when, and what else is affected, above the fold.
3. **Everything up:** the overview must say so calmly in one line and not look empty.
4. **A long monitor name or URL** (80+ characters) must truncate cleanly, with the full text on hover or in the detail view.
5. **The public status page** must look trustworthy to someone who isn't technical, and must not show any URL, host or error text.

---

### Task 1: Two visual directions for the overview

**Files:**
- Create: `design/mockups/directions/a-overview.html`, `design/mockups/directions/b-overview.html`, `design/mockups/directions/README.md`

- [ ] **Step 1:** Build the overview twice with the same data and the same information, in two clearly different directions:
  - **A, "console":** dense table rows, monospace numbers, a compact left sidebar, dark by default.
  - **B, "calm":** more whitespace, grouped sections, a top navigation bar, light by default.
- [ ] **Step 2:** Both directions must include:
  - a "Needs attention" strip at the top (down, then warning, then maintenance)
  - search and filters (group, status, kind)
  - per row: status icon and word, name, kind, target (truncated), last response time, a 24h mini-bar, and since
  - the "all clear" variant toggled by `?allclear` in the URL
- [ ] **Step 3:** In `README.md`, write 3 lines per direction on what it optimises for, and its screenshots (taken with a headless browser if one is available; otherwise say they're missing).
- [ ] **Step 4:** Commit with the message `design: two overview directions for review`.
- [ ] **Step 5: STOP.** Ask the owner to pick A, B, or a mix (and light/dark/both, spec §14). Do not start Task 2 without their answer, and record it in `design/mockups/DECISIONS.md`.

### Task 2: All screens in the chosen direction

**Files:**
- Create: `design/mockups/assets/style.css`, `design/mockups/assets/data.js`, and one HTML page per screen:
  - `index.html` (overview)
  - `monitor.html` (detail)
  - `monitor-edit.html` (add/edit, showing the per-kind fields for http, ping, dns and push)
  - `incident.html` (detail and timeline)
  - `incidents.html` (list)
  - `notifications.html` (channels, with a test-send result shown inline)
  - `maintenance.html`
  - `reports.html` (uptime/SLA table, with an "Export CSV" button)
  - `status-pages.html` (admin list and editor)
  - `public-status.html` (what the public sees)
  - `settings.html` (general, retention, backups, watchdog, users, API tokens, agents)
  - `login.html` and `setup.html` (first run)
- Modify: `design/mockups/DECISIONS.md`

- [ ] **Step 1:** Extract the chosen direction's styles into `style.css` as theme tokens (colours, spacing, type scale, radii). Every status colour must have a matching icon.
- [ ] **Step 2:** Build every page above, linked together through the navigation. Each page needs specific content and states:
  - **Monitor detail:** uptime 24h/7d/30d/90d, a response-time chart (inline SVG with fake data is fine), recent results, recent incidents, and the parent/dependents.
  - **Incident page:** the error message prominent; the timeline (opened → notified (Discord, ntfy) → acknowledged by `admin` → note → resolved); the last 20 results; affected dependents; Acknowledge and Add note.
  - **Add/edit monitor:** inline validation errors shown on two fields.
  - **Settings, agents section:** shows "agent coming in phase 2" placeholder states, with the create-agent dialog that shows the token once.
  - **Alerts off:** two monitors (`core-switch`, `edge-router`) shown as silent parents with a muted-bell icon and "alerts off" in the overview row and the detail header. The add/edit form has the "Send alerts" toggle with one line of help: "Turn off when another tool already alerts on this; it still works as a parent."
  - **Empty states:** no monitors yet; no incidents; no channels configured, with a nudge to add one, because alerts are the point.
- [ ] **Step 3:** Check every page at 390px and 1280px, and fix overflow and truncation (Review Focus 4).
- [ ] **Step 4:** Commit with the message `design: full v1 mockups in the chosen direction`.
- [ ] **Step 5: STOP.** Send the owner the list of pages and how to open them (`design/mockups/index.html`). Record their feedback and the final approval in `DECISIONS.md`. Revise and commit until it's approved. **The UI implementation plan is written only after approval is recorded.**
