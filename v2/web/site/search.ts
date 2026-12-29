// The search on the home page and in the wiki: Sentinel's own Help search,
// over the same articles. The index loads when somebody goes to the field.
import type { HelpHit } from '../src/help/search'
import type { HelpArticle } from '../src/help/types'

export function el<T extends Element = HTMLElement>(id: string): T {
  const found = document.getElementById(id)
  if (!found) throw new Error(`No #${id} on this page`)
  return found as unknown as T
}

type Search = (query: string, limit?: number) => HelpHit[]
let index: Promise<Search> | undefined

async function load(): Promise<Search> {
  const [answer, { createHelpSearch }] = await Promise.all([fetch(`${import.meta.env.BASE_URL}wiki/search.json`), import('../src/help/search')])
  if (!answer.ok) throw new Error(`The search index answered ${answer.status}`)
  return createHelpSearch((await answer.json()) as HelpArticle[])
}
const ready = () =>
  (index ??= load().catch((e: unknown) => {
    index = undefined // The next key tries again.
    throw e
  }))

function result({ article, section, excerpt }: HelpHit): HTMLElement {
  const item = document.createElement('div')
  const link = document.createElement('a')
  link.href = `${import.meta.env.BASE_URL}wiki/${article.slug}/${section.id && `#${section.id}`}`
  link.textContent = section.title ? `${article.title}: ${section.title}` : article.title
  const text = document.createElement('p')
  text.textContent = excerpt
  item.append(link, text)
  return item
}

/** `#query` searches into `#hits`; `#rest` is what shows without a search. */
export function startSearch() {
  const query = el<HTMLInputElement>('query')
  const count = el('count')
  const before = count.textContent
  const show = async () => {
    const words = query.value.trim()
    el('rest').hidden = words !== ''
    if (!words) {
      el('hits').replaceChildren()
      count.textContent = before
      return
    }
    try {
      const search = await ready()
      if (query.value.trim() !== words) return // Typed on meanwhile.
      const hits = search(words, 12)
      el('hits').replaceChildren(...hits.map(result))
      count.textContent = hits.length === 0 ? 'No article has that. Try one word, such as “backup”.' : hits.length === 1 ? '1 article' : `${hits.length === 12 ? 'The best 12' : hits.length} articles`
    } catch {
      count.textContent = 'The search did not load. Check your connection and type again.'
    }
  }
  query.addEventListener('focus', () => void ready().catch(() => undefined), { once: true })
  query.addEventListener('input', () => void show())
  // After a click in the results stays on the same page, show that page.
  addEventListener('hashchange', () => {
    query.value = ''
    void show()
    document.getElementById(location.hash.slice(1))?.scrollIntoView()
  })
  if (query.value) void show()
}
