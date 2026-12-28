import { describe, expect, it } from 'vitest'
import { articlesUsed, buildHelp, headingId, type HelpIndex } from './help'

const index: HelpIndex = { Basics: [['a', 'how-to'], ['b', 'reference']] }
const b = '# B page\n\nText.\n\n## Enable, disable, pause\n\nMore `code`.\n'

describe('buildHelp', () => {
  it('splits an article into searchable sections', () => {
    const { articles, errors } = buildHelp({ a: '# A **page**\n\nFirst line\nof it.\n\n## Twice\n\n- one\n- two\n\n## Twice\n\n| x | y |\n| --- | --- |\n| 1 | 2 |\n', b }, index)
    expect(errors).toEqual([])
    expect(articles[0]).toMatchObject({ title: 'A page', group: 'Basics', type: 'how-to', summary: 'First line of it.' })
    expect(articles[0]?.sections.map((s) => [s.id, s.text])).toEqual([['', 'First line of it.'], ['twice', 'one two'], ['twice-1', 'x y 1 2']])
    expect(articles[0]?.html).toContain('<h2 id="twice-1">')
  })

  it('turns article links into page links', () => {
    const { articles, errors } = buildHelp({ a: '# A\n\nSee [b](b.md#enable-disable-pause), [web](https://example.org/?a=1&b=2).\n', b }, index)
    expect(errors).toEqual([])
    expect(articles[0]?.links).toEqual(['b'])
    expect(articles[0]?.html).toContain('<a href="/help/b#enable-disable-pause">b</a>')
    expect(articles[0]?.html).toContain('href="https://example.org/?a=1&amp;b=2" target="_blank" rel="noopener noreferrer"')
  })

  it('shows HTML as text and refuses script links', () => {
    const { articles, errors } = buildHelp({ a: '# A\n\n<img src=x onerror=alert(1)> [x](javascript:alert(1))\n', b }, index)
    expect(articles[0]?.html).not.toContain('<img')
    expect(articles[0]?.html).not.toContain('href')
    expect(errors).toHaveLength(1)
  })

  it('reports every broken link, missing file and unlisted article', () => {
    const { errors } = buildHelp({ a: '# A\n\n[x](gone.md) [y](b.md#nowhere)\n', extra: '# E\n' }, { G: [['a', 'how-to'], ['b', 'how-to']] })
    expect(errors.join('\n')).toMatch(/b\.md does not exist[\s\S]*extra\.md is not in[\s\S]*gone\.md, which/)
    expect(buildHelp({ a: '# A\n\n[y](b.md#nowhere)\n', b }, index).errors).toEqual(['help/a.md links to b.md#nowhere, but there is no such heading'])
  })
})

it('makes the ids GitHub makes', () => {
  expect(headingId('Is it up? (check mode)')).toBe('is-it-up-check-mode')
  expect(headingId('Enable, disable, pause')).toBe('enable-disable-pause')
})

it('finds the articles pages point to', () => {
  expect(articlesUsed(`{ help: 'hosts' } <HelpLink article="api">`)).toEqual(['hosts', 'api'])
})
