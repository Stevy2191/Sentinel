import { describe, expect, it } from 'vitest'
import { sizes, titleOf } from './watching'

describe('what is watched', () => {
  it('names films and episodes', () => {
    expect(titleOf({ title: 'Example Movie', show: null, season: null, episode: null })).toBe('Example Movie')
    expect(titleOf({ title: 'The One', show: 'Sample Show', season: 2, episode: 4 })).toBe('Sample Show, S2 E4: The One')
    expect(titleOf({ title: '', show: 'Sample Show', season: null, episode: null })).toBe('Sample Show')
    expect(titleOf({ title: '', show: null, season: null, episode: null })).toBe('Unknown')
  })

  it('says the size only when the picture gets another', () => {
    expect(sizes({ method: 'converted', picture: '4K', picture_sent: '1080p' })).toBe('4K to 1080p')
    expect(sizes({ method: 'converted', picture: '1080p', picture_sent: '1080p' })).toBe('')
    expect(sizes({ method: 'direct', picture: '4K', picture_sent: '1080p' })).toBe('')
  })
})
