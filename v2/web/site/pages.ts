// The HTML of the wiki's pages, made while the site is built.
import type { HelpArticle } from '../src/help/types'

/** Articles about the jokes: only the search finds them, as in Sentinel. */
const HIDDEN = 'Hidden'
/** Good ones to start with, on the home page. */
const START = ['install-with-docker-compose', 'first-run-setup', 'add-a-device', 'install-the-agent', 'alerts', 'network-map', 'discovery', 'moving-from-nagios', 'troubleshooting']
const SOURCE = 'https://github.com/Stevy2191/Sentinel/blob/main/v2/help'

export const escape = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')

/** Fills the `{{name}}` blanks of a page. One without a value is a mistake. */
export function fill(template: string, values: Record<string, string>): string {
  return template.replace(/\{\{(\w+)\}\}/g, (_, name: string) => {
    const value = values[name]
    if (value === undefined) throw new Error(`Nothing to put in {{${name}}}`)
    return value
  })
}

/** What wiki.html has blanks for. */
export type Page = Record<'title' | 'description' | 'path' | 'robots' | 'menu' | 'main' | 'aside', string>

const listed = (articles: HelpArticle[]) => articles.filter((a) => a.group !== HIDDEN)

function groups(articles: HelpArticle[]): Array<[string, HelpArticle[]]> {
  const found = new Map<string, HelpArticle[]>()
  for (const a of listed(articles)) found.set(a.group, [...(found.get(a.group) ?? []), a])
  return [...found]
}

/** The first sentence, for lists. */
export function firstSentence(text: string): string {
  const end = /[.?!](?=\s)|:(?=\s|$)/.exec(text)
  const first = end ? text.slice(0, end.index + 1) : text
  return first.replace(/:$/, '.')
}

const entry = (a: HelpArticle, base: string) => `<div><a href="${base}wiki/${a.slug}/">${escape(a.title)}</a><p>${escape(firstSentence(a.summary))}</p></div>`

function menu(articles: HelpArticle[], base: string, current?: HelpArticle): string {
  return groups(articles)
    .map(([name, list]) => {
      const links = list.map((a) => `<li><a href="${base}wiki/${a.slug}/"${a === current ? ' aria-current="page"' : ''}>${escape(a.title)}</a></li>`).join('')
      return `<details${name === current?.group ? ' open' : ''}><summary>${escape(name)}</summary><ul>${links}</ul></details>`
    })
    .join('')
}

export function starters(articles: HelpArticle[], base: string): string {
  return START.map((slug) => {
    const a = articles.find((x) => x.slug === slug)
    if (!a) throw new Error(`site/pages.ts starts with "${slug}", but help/${slug}.md does not exist`)
    return entry(a, base)
  }).join('')
}

export function wikiHome(articles: HelpArticle[], base: string): Page {
  const main = groups(articles)
    .map(([name, list]) => `<h2>${escape(name)}</h2><div class="list">${list.map((a) => entry(a, base)).join('')}</div>`)
    .join('')
  return {
    title: 'Sentinel wiki',
    description: 'How to install, set up and use Sentinel, the self-hosted network and server monitoring.',
    path: 'wiki/',
    robots: 'index',
    menu: menu(articles, base),
    main: `<h1>Wiki</h1><p class="intro">${listed(articles).length} articles, the same as in Sentinel itself, behind the ? on every page.</p>${main}`,
    aside: '',
  }
}

export function articlePage(a: HelpArticle, articles: HelpArticle[], base: string): Page {
  const all = listed(articles)
  const at = all.indexOf(a)
  const step = (to: HelpArticle | undefined, word: string, rel: string) =>
    at >= 0 && to ? `<a rel="${rel}" href="${base}wiki/${to.slug}/"><span>${word}</span>${escape(to.title)}</a>` : '<span></span>'
  // The articles link to each other by their address inside Sentinel.
  const html = a.html.replace(/href="\/help\/([a-z0-9-]+)(#[^"]*)?"/g, (_, slug: string, id = '') => `href="${base}wiki/${slug}/${id}"`)
  const parts = a.sections.filter((s) => s.level === 2)
  return {
    title: `${escape(a.title)} | Sentinel wiki`,
    description: escape(firstSentence(a.summary)),
    path: `wiki/${a.slug}/`,
    robots: a.group === HIDDEN ? 'noindex' : 'index',
    menu: menu(articles, base, a),
    main: `<h1>${escape(a.title)}</h1><div class="article">${html}</div>
      <nav class="steps" aria-label="Previous and next article">${step(all[at - 1], 'Previous', 'prev')}${step(all[at + 1], 'Next', 'next')}</nav>
      <p class="source"><a href="${SOURCE}/${a.slug}.md">See this article on GitHub</a></p>`,
    aside: parts.length > 1 ? `<nav aria-label="On this page"><h2>On this page</h2><ul>${parts.map((s) => `<li><a href="#${escape(s.id)}">${escape(s.title)}</a></li>`).join('')}</ul></nav>` : '',
  }
}

export function notFoundPage(articles: HelpArticle[], base: string): Page {
  return {
    title: 'Page not found | Sentinel',
    description: 'This page does not exist.',
    path: '404.html',
    robots: 'noindex',
    menu: menu(articles, base),
    main: `<h1>This page does not exist</h1><p class="intro">It may have moved. Search for it above, or start at <a href="${base}">the home page</a> or <a href="${base}wiki/">the wiki</a>.</p>`,
    aside: '',
  }
}

/** The search needs the text of the articles, not their HTML. */
export const searchData = (articles: HelpArticle[]): HelpArticle[] => articles.map((a) => ({ ...a, html: '', links: [] }))

export const sitemap = (articles: HelpArticle[], site: string) =>
  `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${['', 'wiki/', ...listed(articles).map((a) => `wiki/${a.slug}/`)].map((p) => `<url><loc>${site}${p}</loc></url>`).join('')}</urlset>\n`
