import { createContext, useContext, useEffect } from 'react'

/** Lets a page name what it shows ("core-sw-01") in the top bar. */
export const CrumbContext = createContext<(label: string | null) => void>(() => {})

export function useCrumb(label: string | undefined): void {
  const set = useContext(CrumbContext)
  useEffect(() => {
    set(label ?? null)
    return () => set(null)
  }, [set, label])
}
