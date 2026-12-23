import { useSyncExternalStore } from 'react'

const query = () => window.matchMedia('(max-width: 767px)')

/** A phone, or a window about as narrow: lists show cards. */
export function useNarrow(): boolean {
  return useSyncExternalStore(
    (changed) => {
      const q = query()
      q.addEventListener('change', changed)
      return () => q.removeEventListener('change', changed)
    },
    () => query().matches,
  )
}
