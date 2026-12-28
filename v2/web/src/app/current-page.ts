import { useMatches } from 'react-router'
import { PAGES, type PageDef, type PageHandle } from './pages'

/** The page the address is on; none on the 404 page. */
export function useCurrentPage(): PageDef | undefined {
  return useMatches()
    .map((m) => (m.handle as PageHandle | undefined)?.page)
    .filter((p) => p !== undefined)
    .pop()
}

export const pageAt = (path: string | undefined) => PAGES.find((p) => p.path === path)
