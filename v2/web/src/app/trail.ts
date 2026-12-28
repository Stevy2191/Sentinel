import { PAGES } from './pages'

const KEY = 'sentinel.trail'
const MENU = new Set(PAGES.filter((p) => p.group).map((p) => p.path))

/** Which page is at each place in this tab's history. */
export type Trail = Array<string | null | undefined>

/** The place of the page shown now; the router numbers them. */
export const placeNow = () => (window.history.state as { idx?: number } | null)?.idx ?? 0

/** Kept for the tab, so a reload does not forget the way. */
export function readTrail(): Trail {
  try {
    const kept: unknown = JSON.parse(sessionStorage.getItem(KEY) ?? '[]')
    return Array.isArray(kept) ? (kept as Trail) : []
  } catch {
    return []
  }
}

export function noteTrail(place: number, path: string): void {
  const trail = readTrail().slice(0, place)
  trail[place] = path
  try {
    sessionStorage.setItem(KEY, JSON.stringify(trail))
  } catch {
    // Without storage, Back takes one step at a time.
  }
}

/** How many steps Back takes from `path` at `place`: to the page from which it
 * was first opened since a page of the menu, so going to and fro between two
 * pages is not walked again. 0 when there is no such page. */
export function stepsBack(trail: Trail, place: number, path: string): number {
  let to = place - 1
  for (let i = place - 1; i >= 0; i--) {
    const at = trail[i]
    if (!at || MENU.has(at)) break
    if (at === path) to = i - 1
  }
  return to < 0 ? 0 : place - to
}
