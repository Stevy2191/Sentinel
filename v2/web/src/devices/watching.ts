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

/** Points a quarter of an hour apart. When one is missing nothing is drawn. */
const GAP = 30 * 60

/** The day up to `until` as a line and the area below it, in a box of this
 * size. */
export function area(points: Array<[at: number, value: number]>, until: number, width: number, height: number): { line: string; fill: string } | null {
  const from = until - 86_400
  const shown = points.filter(([at]) => at >= from && at <= until)
  const most = shown.reduce((m, p) => Math.max(m, p[1]), 0)
  if (most === 0) return null
  const runs: Array<typeof points> = []
  shown.forEach((p, n) => {
    const before = shown[n - 1]
    if (before && p[0] - before[0] <= GAP) runs.at(-1)?.push(p)
    else runs.push([p])
  })
  const x = (at: number) => (((at - from) / 86_400) * width).toFixed(1)
  const y = (v: number) => (height - (v / most) * height).toFixed(1)
  const lines = runs.map((run) => ({ first: x((run[0] as [number, number])[0]), last: x((run.at(-1) as [number, number])[0]), line: `M${run.map(([at, v]) => `${x(at)} ${y(v)}`).join('L')}` }))
  return { line: lines.map((l) => l.line).join(''), fill: lines.map((l) => `${l.line}L${l.last} ${height}L${l.first} ${height}Z`).join('') }
}
