import { afterEach, describe, expect, it, vi } from 'vitest'
import { ApiError, api, isSignedOut, isTemporary } from './client'

function answer(status: number, body: string | null, headers: Record<string, string> = {}) {
  vi.stubGlobal('fetch', vi.fn(async () => new Response(body, { status, headers })))
}

async function failure(): Promise<ApiError> {
  try {
    await api('GET', '/hosts')
  } catch (e) {
    if (e instanceof ApiError) return e
  }
  throw new Error('expected an ApiError')
}

afterEach(() => vi.unstubAllGlobals())

describe('api', () => {
  it('returns the JSON answer, and nothing for 204', async () => {
    answer(200, '[1]')
    expect(await api('GET', '/x')).toEqual([1])
    answer(204, null)
    expect(await api('POST', '/x')).toBeUndefined()
  })

  it("keeps the server's reason, fields and request id", async () => {
    answer(422, JSON.stringify({ error: { code: 'validation_failed', message: 'Some fields need attention.', fields: { name: 'Required.' }, request_id: 'abc' } }))
    const e = await failure()
    expect(e.message).toBe('Some fields need attention.')
    expect(e.fields).toEqual({ name: 'Required.' })
    expect(e.requestId).toBe('abc')
  })

  it('copes with an answer that is not JSON', async () => {
    answer(502, '<html>Bad gateway</html>', { 'x-request-id': 'r1' })
    const e = await failure()
    expect([e.status, e.code, e.requestId]).toEqual([502, 'unexpected', 'r1'])
    expect(isTemporary(e)).toBe(true)
  })

  it('reports an unreachable server', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => { throw new TypeError('failed') }))
    expect((await failure()).status).toBe(0)
  })

  it('tells a missing session from a wrong password', () => {
    expect(isSignedOut(new ApiError(401, 'unauthorized', ''))).toBe(true)
    expect(isSignedOut(new ApiError(401, 'invalid_credentials', ''))).toBe(false)
  })
})
