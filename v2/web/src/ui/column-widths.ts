/** No column gets narrower than this, or than what is in it if that is less. */
export const LEAST = 56

const sum = (of: readonly number[]) => of.reduce((a, b) => a + b, 0)

/** Makes columns fill `room` exactly. Too wide: the widest give way first, so
 * short values stay whole. Too narrow: all grow alike. When even the `least`
 * widths don't fit, those are the answer and the list scrolls sideways. */
export function fitWidths(wanted: readonly number[], least: readonly number[], room: number): number[] {
  const total = sum(wanted)
  if (total <= room) return total > 0 ? wanted.map((w) => (w * room) / total) : [...wanted]
  if (sum(least) >= room) return [...least]
  // The one width that nothing may be wider than, for which it all fits.
  let low = 0
  let high = Math.max(...wanted)
  for (let i = 0; i < 40; i++) {
    const cap = (low + high) / 2
    if (sum(wanted.map((w, n) => Math.max(least[n] ?? 0, Math.min(w, cap)))) > room) high = cap
    else low = cap
  }
  return wanted.map((w, n) => Math.max(least[n] ?? 0, Math.min(w, low)))
}

/** Moves the border at the right of column `at` by `by`. What one side gains
 * the other gives, the nearest column first, so the list stays as wide. */
export function moveBorder(widths: readonly number[], least: readonly number[], at: number, by: number): number[] {
  const next = [...widths]
  const givers = by > 0 ? next.map((_, i) => i).slice(at + 1) : [at]
  let left = Math.abs(by)
  for (const i of givers) {
    const gives = Math.min(left, Math.max(0, (next[i] ?? 0) - (least[i] ?? 0)))
    next[i] = (next[i] ?? 0) - gives
    left -= gives
  }
  const taker = by > 0 ? at : at + 1
  next[taker] = (next[taker] ?? 0) + Math.abs(by) - left
  return next
}

const store = (list: string) => `sentinel.widths.${list}`

/** What somebody dragged the columns of a list to, in this browser. */
export function savedWidths(list: string): Record<string, number> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(store(list)) ?? 'null')
    return saved && typeof saved === 'object' ? Object.fromEntries(Object.entries(saved).filter(([, w]) => Number.isFinite(w) && w > 0)) : {}
  } catch {
    return {}
  }
}

export function saveWidths(list: string, widths: Record<string, number> | null): void {
  try {
    if (widths) localStorage.setItem(store(list), JSON.stringify(widths))
    else localStorage.removeItem(store(list))
  } catch {
    // Private browsing: they last until the page closes.
  }
}
