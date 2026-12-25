import { afterEach, expect, test, vi } from 'vitest'
import { keeps, parts, took, upload } from './backups'

afterEach(() => vi.unstubAllGlobals())

test('what is kept, in words', () => {
  expect(keeps(14, 8, 12)).toBe('Keep 14 daily, 8 weekly, 12 monthly')
  expect(keeps(7, 0, 0)).toBe('Keep 7 daily')
  expect(keeps(0, 0, 0)).toBe('Keep only the newest')
})

test('how long it took', () => {
  expect(took(0)).toBe('under a second')
  expect(took(42)).toBe('42 s')
  expect(took(360)).toBe('6 min')
})

test('a file goes up in parts, in order', async () => {
  expect(parts(0, 10)).toEqual([])
  expect(parts(10, 10)).toEqual([0])
  expect(parts(25, 10)).toEqual([0, 10, 20])

  const calls: string[] = []
  vi.stubGlobal('fetch', (url: string, init: RequestInit) => {
    calls.push(`${init.method} ${url}`)
    if (init.method === 'PUT') return Promise.resolve(new Response(null, { status: 204 }))
    return Promise.resolve(Response.json(url.endsWith('/uploads') ? { id: 'ab12' } : { name: 'x' }))
  })
  const done: number[] = []
  const file = new File([new Uint8Array(100)], 'a.backup')
  await upload(file, (share) => done.push(share), new AbortController().signal)
  expect(calls).toEqual(['POST /api/v2/backups/uploads', 'PUT /api/v2/backups/uploads/ab12?at=0', 'POST /api/v2/backups/uploads/ab12'])
  expect(done).toEqual([1])
})

test('a refused part says why', async () => {
  vi.stubGlobal('fetch', (_: string, init: RequestInit) =>
    Promise.resolve(init.method === 'PUT' ? Response.json({ error: { code: 'conflict', message: 'No space left.' } }, { status: 409 }) : Response.json({ id: 'ab12' })),
  )
  const file = new File([new Uint8Array(100)], 'a.backup')
  await expect(upload(file, () => {}, new AbortController().signal)).rejects.toThrow('No space left.')
})
