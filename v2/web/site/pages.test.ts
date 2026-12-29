import { expect, it } from 'vitest'
import { buildHelp } from '../build/help'
import { articlePage, fill, firstSentence, sitemap, wikiHome } from './pages'

const { articles } = buildHelp(
  { a: '# A & b\n\nFirst. Second.\n\n## One\n\n[c](c.md#two)\n\n## Two\n\nText.\n', c: '# C\n\nSee [a](a.md):\n\n## Two\n', joke: '# Joke\n\nHa.\n' },
  { Basics: [['a', 'how-to'], ['c', 'how-to']], Hidden: [['joke', 'reference']] },
)
const [a, c, joke] = articles

it('links the articles to each other under the folder of the site', () => {
  if (!a || !c || !joke) throw new Error('articles are missing')
  const page = articlePage(a, articles, '/Sentinel/')
  expect(page.main).toContain('href="/Sentinel/wiki/c/#two"')
  expect(page.main).not.toContain('href="/help/')
  expect(page.main).toMatch(/rel="next" href="\/Sentinel\/wiki\/c\/"/)
  expect(page.title).toBe('A &amp; b | Sentinel wiki')
  expect(page.aside).toContain('href="#one"')
  // A joke is no step before or after another article.
  expect(articlePage(c, articles, '/').main).not.toContain('rel="next"')
  expect(articlePage(joke, articles, '/').main).not.toContain('rel="prev"')
})

it('does not list the jokes', () => {
  expect(wikiHome(articles, '/').main).not.toContain('joke')
  expect(sitemap(articles, 'https://example.org/')).not.toContain('joke')
})

it('shortens to a sentence', () => {
  expect(firstSentence('Runs at 2.5 GHz: fast. Yes.')).toBe('Runs at 2.5 GHz.')
  expect(firstSentence('No end')).toBe('No end')
})

it('refuses a blank it has nothing for', () => {
  expect(fill('{{x}}-{{x}}', { x: '$1' })).toBe('$1-$1')
  expect(() => fill('{{y}}', {})).toThrow('{{y}}')
})
