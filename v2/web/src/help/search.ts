import MiniSearch from 'minisearch'
import type { HelpArticle } from './types'

export interface HelpHit {
  article: HelpArticle
  /** The best matching part of it; an empty id is the top. */
  section: { id: string; title: string }
  excerpt: string
}

interface Doc {
  id: string
  slug: string
  section: string
  heading: string
  /** The article's title: on its top part, so that wins for the title alone. */
  title: string
  /** The same title on the other parts, so "pause a host" can match both. */
  under: string
  text: string
}

// Words people use that the articles don't.
const ALSO: Record<string, string[]> = {
  '2fa': ['authenticator'],
  mfa: ['authenticator'],
  otp: ['authenticator'],
  ssl: ['certificate'],
  device: ['host'],
  devices: ['hosts'],
  monitor: ['service'],
  mute: ['pause'],
  silence: ['pause'],
  login: ['sign'],
  threshold: ['settings'],
}
const NOISE = new Set(['a', 'an', 'the', 'do', 'i', 'how', 'to', 'is', 'of', 'my', 'what', 'where', 'can', 'in', 'on', 'for'])

const terms = (query: string) =>
  query
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean)

/** A word with each pair of neighboring letters swapped: the typo that the
 * index's own fuzzy matching counts as two mistakes ("puase"). */
function swaps(word: string): string[] {
  if (word.length < 4) return []
  return Array.from({ length: word.length - 1 }, (_, i) => word.slice(0, i) + (word[i + 1] ?? '') + (word[i] ?? '') + word.slice(i + 2))
}

/** Searches the articles, forgiving typos, best article first. */
export function createHelpSearch(articles: HelpArticle[]): (query: string, limit?: number) => HelpHit[] {
  const bySlug = new Map(articles.map((a) => [a.slug, a]))
  const index = new MiniSearch<Doc>({
    fields: ['title', 'heading', 'under', 'text'],
    storeFields: ['slug', 'section', 'heading', 'text'],
    processTerm: (t) => (NOISE.has(t.toLowerCase()) ? null : t.toLowerCase()),
    searchOptions: {
      boost: { title: 5, heading: 3 },
      prefix: true,
      fuzzy: (t) => (t.length > 7 ? 2 : t.length > 3 ? 1 : false),
      weights: { fuzzy: 0.3, prefix: 0.6 },
    },
  })
  index.addAll(
    articles.flatMap((a) =>
      a.sections.map((s) => ({ id: `${a.slug}#${s.id}`, slug: a.slug, section: s.id, heading: s.id ? s.title : '', title: s.id ? '' : a.title, under: s.id ? a.title : '', text: s.text })),
    ),
  )

  const known = new Set(articles.flatMap((a) => a.sections.flatMap((s) => [...terms(s.title), ...terms(s.text)])))

  return (query, limit = 12) => {
    const words = terms(query).flatMap((w) => (known.has(w) ? [w] : [w, ...swaps(w).filter((s) => known.has(s))]))
    if (words.length === 0) return []
    const all = words.flatMap((w) => [w, ...(ALSO[w] ?? [])]).join(' ')
    const hits = new Map<string, HelpHit>()
    for (const r of index.search(all)) {
      const article = bySlug.get(String(r.slug))
      if (!article || hits.has(article.slug)) continue
      hits.set(article.slug, {
        article,
        section: { id: String(r.section), title: String(r.heading) },
        excerpt: r.section ? excerpt(String(r.text), r.terms) : article.summary,
      })
      if (hits.size === limit) break
    }
    return [...hits.values()]
  }
}

/** About 180 characters around the first matching word. */
export function excerpt(text: string, found: string[]): string {
  const max = 180
  if (text.length <= max) return text
  const lower = text.toLowerCase()
  const at = Math.min(...found.map((t) => lower.indexOf(t)).filter((i) => i >= 0), text.length)
  let start = at === text.length ? 0 : Math.max(0, at - 60)
  if (start > 0) start = text.indexOf(' ', start) + 1
  const end = start + max >= text.length ? text.length : text.lastIndexOf(' ', start + max)
  return `${start > 0 ? '…' : ''}${text.slice(start, end)}${end < text.length ? '…' : ''}`
}
