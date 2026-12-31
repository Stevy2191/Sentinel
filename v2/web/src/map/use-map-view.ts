import { useRef, useState } from 'react'
import { DEFAULT_VIEW, type MapView } from './map'
import { SHOWS, type Shows } from './sites'

const KEY = 'sentinel.network-map'

interface Kept {
  view: MapView
  /** The map that was open last. */
  folder: number | null
  /** What a map of several sites shows; null until somebody chooses. What was
   * kept as `shows`, before a click on a site opened it, no longer counts. */
  opens: Shows | null
}

function read(): Kept {
  try {
    const kept = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<Kept>
    const view = { ...DEFAULT_VIEW, ...kept.view }
    return { view: [3, 6, 12].includes(view.fold) ? view : DEFAULT_VIEW, folder: kept.folder ?? null, opens: SHOWS.find((s) => s === kept.opens) ?? null }
  } catch {
    return { view: DEFAULT_VIEW, folder: null, opens: null }
  }
}

/** How someone looks at maps, remembered in this browser. */
export function useMapView() {
  const [kept, set] = useState(read)
  // Two changes from one click both count.
  const latest = useRef(kept)
  const keep = (change: Partial<Kept>) => {
    const next = { ...latest.current, ...change }
    latest.current = next
    set(next)
    try {
      localStorage.setItem(KEY, JSON.stringify(next))
    } catch {
      // Private browsing: it lasts until the page closes.
    }
  }
  return {
    ...kept,
    change: (view: Partial<MapView>) => keep({ view: { ...latest.current.view, ...view } }),
    opened: (folder: number) => keep({ folder }),
    show: (opens: Shows) => keep({ opens }),
  }
}
