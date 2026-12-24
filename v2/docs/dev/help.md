# Your own Help articles and runbooks

Sentinel's own articles are files in `v2/help/`, built into the web app
([web.md](web.md)). The articles people write are in the database
(migration 0060) and only the web app's `useHelp` puts the two together.

## Articles

- `help_articles`: a slug, a title and the Markdown. A slug always starts
  with `our-`, so it can never hide a built-in article, also not one that
  a later release adds. It is made from the title once and then stays, so
  links keep working when the title changes.
- `crate::markdown::article` makes the HTML, the same way as notes: raw
  HTML is shown as text, and only `http`, `https` and `mailto` links get
  through. Pictures only from `/api/v2/help/images/`, so opening an article
  never asks another server for anything. The web app shows this HTML as it
  is; nothing else may write to it.
- Reading needs a sign-in, writing `settings.manage`. They are not limited
  to sites; the Help article says so.

## Pictures

`help_images` holds the bytes. `crate::help::add_image` looks at the first
bytes, not at what the browser says, and takes PNG, JPEG, GIF and WebP. SVG
is refused because it can hold scripts. Pictures no article uses any more
are removed (`sweep_images`) once they are a day old, when an article is saved or deleted.

## Runbooks

A runbook is a link to an article: `services.runbook`, or the inherited
setting `help.runbook` on the host ([folders.md](folders.md)).
`crate::help::runbook` picks the service's own before the host's. The
problem page asks `GET /problems/{id}/runbook`, which follows the problem's
scope.

An article in use cannot be deleted. For services the foreign key makes
sure; for the setting `store::help::uses` looks in hosts, folders and rules.
