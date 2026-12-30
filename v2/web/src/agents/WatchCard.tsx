import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api } from '../api/client'
import type { DeviceOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { LIVE } from '../live/live'
import { Button, Card, Checkbox } from '../ui'
import { changesOf, watchables, type Watchable } from './watching'

/** What to watch on a server that just arrived. What fits it is checked. */
export function WatchCard({ host, onAnother }: { host: { id: number; name: string }; onAnother?: () => void }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const path = `/hosts/${host.id}/offers`
  const values = useDeviceValues(host.id)
  // Its first report brings them, some seconds after it arrived.
  const offers = useQuery({
    queryKey: ['host', host.id, 'offers'],
    queryFn: ({ signal }) => api<DeviceOffers>('GET', path, undefined, signal),
    refetchInterval: (q) => (q.state.data?.offers.some((o) => o.kind === 'agent') ? false : 3_000),
    meta: LIVE,
  })
  const [changed, setChanged] = useState<ReadonlyMap<string, boolean>>(new Map())
  const { watched, more } = watchables(values.data ?? [], offers.data?.offers ?? [])
  const save = useMutation({
    mutationFn: async () => {
      const { watch, remove } = changesOf([...watched, ...more.flatMap((g) => g.items)], changed)
      if (watch.length > 0) await api('POST', path, { watch: watch.map(({ kind, metric, instance }) => ({ kind, metric, instance })) })
      for (const id of remove) await api('DELETE', `/services/${id}`)
    },
    // Also after an error: some of it may be done.
    onSettled: () => client.invalidateQueries(),
    onSuccess: () => navigate(`/hosts/${host.id}`, { replace: true }),
  })
  const boxes = (items: Watchable[], label: string) => (
    <ul aria-label={label} className="grid gap-x-6 gap-y-2 sm:grid-cols-2">
      {items.map((w) => (
        <li key={w.key}>
          <Checkbox label={w.name} help={w.now} checked={changed.get(w.key) ?? w.watched} onChange={(e) => setChanged(new Map(changed).set(w.key, e.target.checked))} />
        </li>
      ))}
    </ul>
  )
  return (
    <Card title={`What should Sentinel watch on ${host.name}?`} detail="What fits this server is checked already.">
      {offers.error && !offers.data ? (
        <ErrorState error={offers.error} what="what it offers" onRetry={() => void offers.refetch()} />
      ) : watched.length + more.length === 0 ? (
        <p role="status" className="text-sm text-muted">
          Its first full report is on the way. This takes up to a minute.
        </p>
      ) : (
        <div className="space-y-4">
          <Checkbox label="Agent reports" help="Every other check needs this one." checked disabled />
          {boxes(watched, 'Watched')}
          {more.map((g) => (
            <details key={g.title} className="rounded-lg border border-line px-4 py-3">
              <summary className="cursor-pointer text-sm font-medium">
                More: {g.title} <span className="font-normal text-muted">({g.items.length})</span>
              </summary>
              <div className="mt-3 max-h-72 overflow-y-auto">{boxes(g.items, g.title)}</div>
            </details>
          ))}
        </div>
      )}
      <FormError error={save.error} />
      <div className="mt-4 flex flex-wrap items-center gap-2">
        <p className="text-sm text-muted">Everything can be changed later on its page.</p>
        <div className="ml-auto flex gap-2">
          {onAnother && <Button onClick={onAnother}>Add another</Button>}
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate()}>
            Save
          </Button>
        </div>
      </div>
    </Card>
  )
}
