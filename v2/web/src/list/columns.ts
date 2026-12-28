import { useCallback, useState } from 'react'

const key = (list: string) => `sentinel.columns.${list}`

/** Which columns of a list are hidden, remembered in this browser. */
export function useHiddenColumns(list: string, initial: readonly string[] = []) {
  const [hidden, setHidden] = useState<readonly string[]>(() => {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem(key(list)) ?? 'null')
      return Array.isArray(saved) ? saved.filter((k) => typeof k === 'string') : initial
    } catch {
      return initial
    }
  })
  const toggle = useCallback(
    (column: string) =>
      setHidden((h) => {
        const next = h.includes(column) ? h.filter((k) => k !== column) : [...h, column]
        try {
          localStorage.setItem(key(list), JSON.stringify(next))
        } catch {
          // Private browsing: it lasts until the page closes.
        }
        return next
      }),
    [list],
  )
  return { hidden, toggle }
}
