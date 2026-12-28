import { useEffect, useState } from 'react'

const minute = () => Math.floor(Date.now() / 60_000) * 60

/** From when to when a graph goes; the last so many hours move along. */
export function useWindow(hours: number, between: [from: number, to: number] | null): [from: number, to: number] {
  const [now, setNow] = useState(minute)
  useEffect(() => {
    if (between) return
    const timer = setInterval(() => {
      if (!document.hidden) setNow(minute())
    }, 60_000)
    return () => clearInterval(timer)
  }, [between])
  return between ?? [now - hours * 3600, now]
}

/** A color for each value that stays when another one goes. */
export function useColorPlaces(ids: number[]): number[] {
  const [places, setPlaces] = useState(new Map<number, number>())
  if (ids.length !== places.size || ids.some((id) => !places.has(id))) {
    const next = new Map([...places].filter(([id]) => ids.includes(id)))
    for (const id of ids) {
      const taken = new Set(next.values())
      if (!next.has(id)) next.set(id, ids.findIndex((_, i) => !taken.has(i)))
    }
    setPlaces(next)
    return ids.map((id) => next.get(id) ?? 0)
  }
  return ids.map((id) => places.get(id) ?? 0)
}
