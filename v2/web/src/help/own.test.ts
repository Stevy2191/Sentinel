import { expect, test } from 'vitest'
import { ownArticle } from './own'

test('your own articles look like the others', () => {
  const words = 'word '.repeat(420).trim()
  const a = ownArticle({
    slug: 'our-list',
    title: 'Our list',
    html: '<p>x</p>',
    sections: [
      { id: '', title: 'Our list', level: 1, text: '' },
      { id: 'who', title: 'Who', level: 2, text: words },
    ],
    links: [],
    updated_at: '2026-12-24T02:00:00Z',
    updated_by: 'alex',
  })
  expect(a.minutes).toBe(2)
  expect(a.summary).toHaveLength(160)
  expect(a.summary.endsWith('word…')).toBe(true)
  expect(a.own?.updated_by).toBe('alex')
})
