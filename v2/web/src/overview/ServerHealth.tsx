import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import type { SystemHealth } from '../system/health'
import { CheckTiles, DatabaseTile, MachineTiles } from '../system/Tiles'
import { Chip } from '../ui/Chip'

/** How Sentinel's own server is doing, for who manages it. */
export function ServerHealth() {
  const h = useQuery({ queryKey: ['system-health'], queryFn: ({ signal }) => api<SystemHealth>('GET', '/system/health', undefined, signal), refetchInterval: 15_000 }).data
  if (!h) return null
  const bad = h.components.filter((c) => c.state === 'slow' || c.state === 'down')
  return (
    <section aria-labelledby="server-health">
      <div className="mb-3 flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h2 id="server-health" className="font-semibold">
          Sentinel server health
        </h2>
        {bad.length > 0 ? <Chip kind={bad.some((c) => c.state === 'down') ? 'crit' : 'warn'}>▲ {bad.map((c) => `${c.part}: ${c.state}`).join(', ')}</Chip> : <Chip kind="ok">✓ OK</Chip>}
        <Link to="/admin/system" className="ml-auto text-sm text-brand hover:underline">
          System health
        </Link>
      </div>
      <dl className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        <MachineTiles h={h} />
        <CheckTiles h={h} />
        <DatabaseTile h={h} />
      </dl>
    </section>
  )
}
