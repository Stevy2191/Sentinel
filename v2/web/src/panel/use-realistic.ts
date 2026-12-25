import { useState } from 'react'

const KEY = 'sentinel.front-panel'

/** Realistic drawings or simple ones, remembered in this browser. */
export function useRealistic() {
  const [realistic, set] = useState(() => {
    try {
      return localStorage.getItem(KEY) !== 'simple'
    } catch {
      return true
    }
  })
  return [
    realistic,
    (on: boolean) => {
      set(on)
      try {
        localStorage.setItem(KEY, on ? 'realistic' : 'simple')
      } catch {
        // Private browsing: it lasts until the page closes.
      }
    },
  ] as const
}
