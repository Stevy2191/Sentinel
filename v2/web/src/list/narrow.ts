import { useCallback, useSyncExternalStore } from 'react'

function useWindow(media: string): boolean {
  const watch = useCallback(
    (changed: () => void) => {
      const q = window.matchMedia(media)
      q.addEventListener('change', changed)
      return () => q.removeEventListener('change', changed)
    },
    [media],
  )
  return useSyncExternalStore(watch, () => window.matchMedia(media).matches)
}

/** A phone, or a window about as narrow: lists show cards. */
export const useNarrow = () => useWindow('(max-width: 767px)')

/** Room for a form beside a list. */
export const useWide = () => useWindow('(min-width: 1360px)')
