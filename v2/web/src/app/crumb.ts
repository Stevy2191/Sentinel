import { createContext, useContext, useEffect } from 'react'

export interface Crumb {
  /** What the page shows, such as a host's name. */
  label: string
  /** The page it belongs to, when that is a detail page itself. */
  parent?: { label: string; to: string }
}

/** Lets a page name what it shows ("core-sw-01") in the top bar. */
export const CrumbContext = createContext<(crumb: Crumb | null) => void>(() => {})

export function useCrumb(label: string | undefined, parent?: Crumb['parent']): void {
  const set = useContext(CrumbContext)
  const [name, to] = [parent?.label, parent?.to]
  useEffect(() => {
    set(label === undefined ? null : { label, parent: name !== undefined && to !== undefined ? { label: name, to } : undefined })
    return () => set(null)
  }, [set, label, name, to])
}
