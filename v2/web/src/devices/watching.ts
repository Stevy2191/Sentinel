import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'

/** Something the device tells of, and the check of it if there is one. */
export interface Watchable {
  service_id: number | null
  service_state: 'enabled' | 'disabled' | 'paused' | null
}

/** Somebody is told when something is wrong with it. */
export const isWatched = (w: Watchable) => w.service_id !== null && w.service_state === 'enabled'

/** Turns alerts on or off: a check for each, which stays when it is turned
 * off, with its history. `metric` is what the check looks at. */
export function useWatch(host: number, metric: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: async ({ items, on }: { items: Array<Watchable & { instance: string }>; on: boolean }) => {
      const fresh = items.filter((t) => t.service_id === null)
      if (on && fresh.length > 0) await api('POST', `/hosts/${host}/offers`, { watch: fresh.map(({ instance }) => ({ metric, instance })) })
      for (const t of items) if (t.service_id !== null && isWatched(t) !== on) await api('POST', `/services/${t.service_id}/state`, { state: on ? 'enabled' : 'disabled' })
    },
    onSettled: () => client.invalidateQueries(),
  })
}

/** A day as a line and the area below it, in a box of this size. */
export function area(points: Array<[number, number]>, width: number, height: number): { line: string; fill: string } | null {
  const [first, last] = [points[0], points.at(-1)]
  const most = points.reduce((m, p) => Math.max(m, p[1]), 0)
  if (!first || !last || last[0] === first[0] || most === 0) return null
  const xy = points.map(([at, v]) => `${(((at - first[0]) / (last[0] - first[0])) * width).toFixed(1)} ${(height - (v / most) * height).toFixed(1)}`)
  const line = `M${xy.join('L')}`
  return { line, fill: `${line}L${width} ${height}L0 ${height}Z` }
}
