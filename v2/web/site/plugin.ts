// Puts the articles of v2/help into the site: a page for each, made from
// wiki.html, and the data of the search.
import { readFileSync } from 'node:fs'
import { basename } from 'node:path'
import { fileURLToPath } from 'node:url'
import type { Plugin } from 'vite'
import { loadHelp } from '../build/help'
import type { HelpArticle } from '../src/help/types'
import { articlePage, fill, notFoundPage, searchData, sitemap, starters, wikiHome, type Page } from './pages'
import { units } from './units'

const path = (to: string) => fileURLToPath(new URL(to, import.meta.url))

export function sitePlugin(origin: string): Plugin {
  let base = '/'
  let articles: HelpArticle[] = []
  return {
    name: 'sentinel-site',
    enforce: 'post',
    configResolved(config) {
      base = config.base
    },
    buildStart() {
      articles = loadHelp(path('../../help/'), path('../src/'))
    },
    transformIndexHtml: {
      order: 'pre',
      handler(html, { filename }) {
        // wiki.html keeps its blanks until every article fills them.
        if (basename(filename) !== 'index.html') return
        return fill(html, { site: origin + base, base, units: units(articles, base), starters: starters(articles, base), count: String(articles.filter((a) => a.group !== 'Hidden').length) })
      },
    },
    generateBundle(_, bundle) {
      const made = bundle['wiki.html']
      if (made?.type !== 'asset') return
      const template = String(made.source)
      delete bundle['wiki.html']
      const add = (fileName: string, source: string) => this.emitFile({ type: 'asset', fileName, source })
      const page = (fileName: string, parts: Page) => add(fileName, fill(template, { site: origin + base, base, ...parts }))

      page('wiki/index.html', wikiHome(articles, base))
      for (const a of articles) page(`wiki/${a.slug}/index.html`, articlePage(a, articles, base))
      page('404.html', notFoundPage(articles, base))
      add('wiki/search.json', JSON.stringify(searchData(articles)))
      // Chat apps show it beside a link; they need an address that stays.
      this.emitFile({ type: 'asset', fileName: 'preview.jpg', source: readFileSync(path('./img/preview.jpg')) })
      add('sitemap.xml', sitemap(articles, origin + base))
    },
  }
}
