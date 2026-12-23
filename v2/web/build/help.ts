// Turns v2/help/*.md into the data the Help pages show, and refuses to
// build when something points at an article or heading that is not there.
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { Marked, type Token, type Tokens } from 'marked'
import type { HelpArticle, HelpSection } from '../src/help/types'

const escape = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')

/** The id GitHub gives a heading, so links work there too. */
export function headingId(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, '')
    .trim()
    .replace(/\s/g, '-')
}

/** Text without Markdown, for search and summaries. */
export function plain(tokens: Token[] = []): string {
  return tokens
    .map((t): string => {
      if (t.type === 'table') {
        const table = t as Tokens.Table
        return [table.header, ...table.rows].map((row) => row.map((c) => plain(c.tokens)).join(' ')).join(' ')
      }
      if (t.type === 'list') return (t as Tokens.List).items.map((i) => plain(i.tokens)).join(' ')
      if (t.type === 'space') return ' '
      if (t.type === 'br') return ' '
      if ('tokens' in t && t.tokens) return plain(t.tokens)
      return 'text' in t ? String(t.text) : ''
    })
    .join('')
    .replace(/\s+/g, ' ')
}

export type HelpIndex = Record<string, Array<[slug: string, type: HelpArticle['type']]>>

/** Parses the articles. `errors` lists every problem found. */
export function buildHelp(files: Record<string, string>, index: HelpIndex): { articles: HelpArticle[]; errors: string[] } {
  const errors: string[] = []
  const wanted: Array<{ from: string; slug: string; id: string }> = []
  const articles: HelpArticle[] = []
  const listed = new Set<string>()

  for (const [group, entries] of Object.entries(index)) {
    for (const [slug, type] of entries) {
      const source = files[slug]
      if (listed.has(slug)) errors.push(`help/index.json lists ${slug} twice`)
      listed.add(slug)
      if (source === undefined) {
        errors.push(`help/index.json lists ${slug}, but help/${slug}.md does not exist`)
        continue
      }
      articles.push(parse(slug, source, group, type, wanted, errors))
    }
  }
  for (const slug of Object.keys(files)) {
    if (!listed.has(slug)) errors.push(`help/${slug}.md is not in help/index.json; add it to a group`)
  }
  for (const { from, slug, id } of wanted) {
    if (files[slug] === undefined) errors.push(`help/${from}.md links to ${slug}.md, which does not exist`)
    else if (id && !articles.find((a) => a.slug === slug)?.sections.some((s) => s.id === id)) {
      errors.push(`help/${from}.md links to ${slug}.md#${id}, but there is no such heading`)
    }
  }
  return { articles, errors }
}

function parse(
  slug: string,
  source: string,
  group: string,
  type: HelpArticle['type'],
  wanted: Array<{ from: string; slug: string; id: string }>,
  errors: string[],
): HelpArticle {
  const links = new Set<string>()
  const ids = new Map<string, number>()
  const uniqueId = (text: string) => {
    const base = headingId(text)
    const n = ids.get(base) ?? 0
    ids.set(base, n + 1)
    return n === 0 ? base : `${base}-${n}`
  }

  const marked = new Marked({
    gfm: true,
    renderer: {
      // Articles are Markdown only; anything that looks like HTML is text.
      html: ({ text }) => escape(text),
      heading({ tokens, depth }) {
        return `<h${depth} id="${uniqueId(plain(tokens))}">${this.parser.parseInline(tokens)}</h${depth}>\n`
      },
      link({ href, tokens }) {
        const text = this.parser.parseInline(tokens)
        const local = /^(?:([a-z0-9-]+)\.md)?(?:#(.+))?$/.exec(href)
        if (local && href) {
          const target = local[1] ?? slug
          const id = local[2] ?? ''
          wanted.push({ from: slug, slug: target, id })
          if (target !== slug) links.add(target)
          return `<a href="/help/${target}${id && `#${escape(id)}`}">${text}</a>`
        }
        if (!/^https?:\/\//.test(href)) {
          errors.push(`help/${slug}.md has a link to ${href}; use another article (name.md) or an http(s) address`)
          return text
        }
        return `<a href="${escape(href)}" target="_blank" rel="noopener noreferrer">${text}</a>`
      },
      table(token) {
        const row = (cells: Tokens.TableCell[], tag: string) =>
          `<tr>${cells.map((c) => `<${tag}>${this.parser.parseInline(c.tokens)}</${tag}>`).join('')}</tr>`
        return `<div class="help-table"><table><thead>${row(token.header, 'th')}</thead><tbody>${token.rows.map((r) => row(r, 'td')).join('')}</tbody></table></div>\n`
      },
    },
  })

  const tokens = marked.lexer(source)
  const first = tokens.findIndex((t) => t.type === 'heading')
  const head = tokens[first] as Tokens.Heading | undefined
  if (!head || head.depth !== 1) errors.push(`help/${slug}.md must start with a "# Title"`)
  const body = tokens.slice(first + 1)
  const title = plain(head?.tokens)

  const sections: HelpSection[] = [{ id: '', title, level: 1, text: '' }]
  const sectionIds = new Map<string, number>()
  for (const t of body) {
    if (t.type === 'heading') {
      const h = t as Tokens.Heading
      const text = plain(h.tokens)
      const base = headingId(text)
      const n = sectionIds.get(base) ?? 0
      sectionIds.set(base, n + 1)
      sections.push({ id: n === 0 ? base : `${base}-${n}`, title: text, level: h.depth, text: '' })
    } else {
      const last = sections[sections.length - 1]
      if (last) last.text = `${last.text} ${plain([t])}`.trim()
    }
  }
  const words = sections.reduce((n, s) => n + s.text.split(' ').length, 0)
  const lead = body.find((t) => t.type === 'paragraph') as Tokens.Paragraph | undefined
  return {
    slug,
    title,
    group,
    type,
    summary: plain(lead?.tokens),
    minutes: Math.max(1, Math.round(words / 200)),
    html: marked.parser(body),
    sections,
    links: [...links],
  }
}

/** Articles that pages name (`help: 'x'` in pages.ts, `article="x"`). */
export function articlesUsed(source: string): string[] {
  return [...source.matchAll(/\bhelp: '([^']*)'|\barticle="([^"]*)"/g)].map((m) => m[1] ?? m[2] ?? '')
}

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((f) => {
    const path = join(dir, f.name)
    if (f.isDirectory()) return sources(path)
    return /(?<!\.test)\.tsx?$/.test(f.name) ? [path] : []
  })
}

/** Reads the help folder and the app's own code, and throws on any problem. */
export function loadHelp(helpDir: string, srcDir: string): HelpArticle[] {
  const files: Record<string, string> = {}
  for (const f of readdirSync(helpDir)) {
    if (f.endsWith('.md')) files[f.slice(0, -3)] = readFileSync(join(helpDir, f), 'utf8')
  }
  const indexFile = join(helpDir, 'index.json')
  const index = existsSync(indexFile) ? (JSON.parse(readFileSync(indexFile, 'utf8')) as HelpIndex) : {}
  const { articles, errors } = buildHelp(files, index)
  for (const path of sources(srcDir)) {
    for (const slug of articlesUsed(readFileSync(path, 'utf8'))) {
      if (files[slug] === undefined) errors.push(`${path} points to the help article "${slug}", but help/${slug}.md does not exist`)
    }
  }
  if (errors.length > 0) throw new Error(`Help articles need attention:\n- ${errors.join('\n- ')}`)
  return articles
}
