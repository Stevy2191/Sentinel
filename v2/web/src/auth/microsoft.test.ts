import { describe, expect, it } from 'vitest'
import { finishBody } from './microsoft'

describe('coming back from Microsoft', () => {
  it('passes on what the server needs, and nothing else', () => {
    expect(finishBody('?code=a%2Bb&state=s&session_state=x')).toEqual({ state: 's', code: 'a+b' })
    expect(finishBody('?error=access_denied&error_description=AADSTS50105%3A+no&state=s')).toEqual({ state: 's', error: 'access_denied', error_description: 'AADSTS50105: no' })
  })
  it('knows an address someone typed', () => {
    expect(finishBody('')).toBeNull()
    expect(finishBody('?code=a')).toBeNull()
  })
})
