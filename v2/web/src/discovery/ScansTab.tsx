import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { Confirm } from '../feedback/Confirm'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Time } from '../time/Time'
import { Button, useToast, type Column } from '../ui'
import { count, going, runText, useFound, useScans, whenText, type Scan } from './discovery'

const RUN = { waiting: 'Waiting', running: 'Running', done: 'Done', failed: 'Failed', stopped: 'Stopped' }
const lines = (all: string[]) => (all.length <= 2 ? all.join(', ') : `${all.slice(0, 2).join(', ')} and ${all.length - 2} more`)

const FACETS: Facet<Scan>[] = [
  { key: 'policy', label: 'Looks for', of: (s) => ({ key: String(s.policy.id), name: s.policy.name }) },
  { key: 'when', label: 'When', of: (s) => (s.repeat ? { key: 'repeats', name: 'By itself' } : { key: 'once', name: 'By hand' }) },
  { key: 'last', label: 'Last run', none: 'Never', of: (s) => s.last_run && { key: s.last_run.state, name: RUN[s.last_run.state] } },
]
const SEARCH = (s: Scan) => [s.name, ...s.ranges, s.folder?.name]
const BY_NAME = { key: 'name', dir: 'asc' } as const

/** Every scan: where it looks, when, and how the last run went. */
export function ScansTab({ onEdit, onNew }: { onEdit: (s: Scan) => void; onNew: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const scans = useScans()
  const found = useFound(false).data
  const waiting = (s: Scan) => found?.filter((f) => f.scan?.id === s.id).length ?? 0
  const [gone, setGone] = useState<Scan | null>(null)
  const act = useMutation({
    mutationFn: ({ scan, what }: { scan: Scan; what: 'run' | 'stop' }) => api('POST', `/discovery/scans/${scan.id}/${what}`),
    onError: (e) => toast.push({ kind: 'error', title: 'That did not work', detail: e.message }),
    onSettled: () => client.invalidateQueries({ queryKey: ['discovery', 'scans'] }),
  })
  const remove = useMutation({
    mutationFn: (s: Scan) => api('DELETE', `/discovery/scans/${s.id}`),
    onSuccess: () => {
      setGone(null)
      void client.invalidateQueries({ queryKey: ['discovery'] })
    },
  })
  if (scans.error && !scans.data) return <ErrorState error={scans.error} what="the scans" onRetry={() => void scans.refetch()} full />
  const columns: Column<Scan>[] = [
    { key: 'name', header: 'Scan', sortValue: (s) => s.name, render: (s) => <span className="font-medium">{s.name}</span> },
    {
      key: 'ranges',
      header: 'Ranges',
      sortValue: (s) => s.ranges[0],
      render: (s) => (
        <span title={[...s.ranges, ...s.exclusions.map((x) => `not ${x}`)].join('\n')}>
          <span className="font-mono">{lines(s.ranges)}</span>
          {s.exclusions.length > 0 && <span className="text-muted"> except {lines(s.exclusions)}</span>}
          {s.method === 'neighbors' && <span className="block text-xs text-muted">From neighbor to neighbor</span>}
        </span>
      ),
    },
    { key: 'policy', header: 'Looks for', sortValue: (s) => s.policy.name },
    { key: 'when', header: 'When', sortValue: (s) => s.next_at, render: (s) => whenText(s) },
    {
      key: 'last',
      header: 'Last run',
      sortValue: (s) => s.last_run?.queued_at,
      render: (s) => (
        <>
          <span className={s.last_run?.state === 'failed' ? 'text-crit' : undefined}>{runText(s.last_run)}</span>
          {s.last_run?.ended_at && (
            <span className="block text-xs text-muted">
              <Time at={s.last_run.ended_at} style="relative" />
            </span>
          )}
          {s.last_run?.state === 'running' && <progress className="mt-1 block h-1.5 w-40 accent-brand" aria-label={`Progress of ${s.name}`} value={s.last_run.done} max={s.last_run.total || 1} />}
        </>
      ),
    },
    {
      key: 'inbox',
      header: 'Inbox',
      sortValue: waiting,
      render: (s) =>
        waiting(s) > 0 ? (
          <Link to={`/config/discovery?scan=${s.id}`} className="tabular-nums text-brand hover:underline">
            {count(waiting(s), 'device')}
          </Link>
        ) : (
          <span className="text-muted">—</span>
        ),
    },
    {
      key: 'actions',
      header: '',
      align: 'right',
      render: (s) => (
        <span className="inline-flex gap-2">
          <Button size="sm" aria-label={`${going(s) ? 'Stop' : 'Run'} ${s.name}`} disabled={act.isPending} onClick={() => act.mutate({ scan: s, what: going(s) ? 'stop' : 'run' })}>
            {going(s) ? 'Stop' : 'Run now'}
          </Button>
          <Button size="sm" aria-label={`Change ${s.name}`} onClick={() => onEdit(s)}>
            Change
          </Button>
          <Button size="sm" aria-label={`Delete ${s.name}`} onClick={() => setGone(s)}>
            Delete
          </Button>
        </span>
      ),
    },
  ]
  return (
    <>
      <SiftedTable
        facets={FACETS}
        search={SEARCH}
        placeholder="Scan or range"
        label="Scans"
        columns={columns}
        rows={scans.data ?? []}
        rowKey={(s) => String(s.id)}
        loading={scans.isPending}
        usual={BY_NAME}
        empty={
          <EmptyState title="No scans yet" action={<Button onClick={onNew}>Scan subnets</Button>}>
            A scan looks only at the ranges you give it.
          </EmptyState>
        }
      />
      {gone && (
        <Confirm title="Delete this scan?" action="Delete" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate(gone)} onClose={() => setGone(null)}>
          {gone.name} will not run any more. What it found stays in the inbox.
        </Confirm>
      )}
    </>
  )
}
