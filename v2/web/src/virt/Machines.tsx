import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { FormError } from '../feedback/FormError'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { StateBadge } from '../status/StateBadge'
import { bytes, count, uptime } from '../system/health'
import { Time } from '../time/Time'
import { Button, type Column } from '../ui'
import { Chip } from '../ui/Chip'
import { AddMachinesDialog } from './AddMachinesDialog'
import { Bar } from './Bar'
import { SameDialog } from './SameDialog'
import { KIND, STANDINGS, STATUS, pct, standing, type Machine } from './virt'

const FACETS: Facet<Machine>[] = [
  { key: 'here', label: 'In Sentinel', of: (m) => ({ key: standing(m), ...STANDINGS[standing(m)] }) },
  { key: 'cluster', label: 'Cluster', of: (m) => ({ key: String(m.cluster.id), name: m.cluster.name }) },
  { key: 'node', label: 'Node', of: (m) => ({ key: m.node, name: m.node }) },
  { key: 'status', label: 'State', of: (m) => ({ key: m.status, name: STATUS[m.status].word }) },
  { key: 'kind', label: 'Type', of: (m) => ({ key: m.kind, name: KIND[m.kind] }) },
  { key: 'backup', label: 'Backup job', of: (m) => ({ key: m.covered === false ? 'none' : 'covered', name: m.covered === false ? 'None' : 'Covered' }) },
]
const SEARCH = (m: Machine) => [m.name, String(m.vmid), ...m.addresses, ...m.tags, m.host?.name]
const USUAL = { key: 'host', dir: 'asc' } as const
/** The server takes so many at once. */
const MOST = 100
const key = (m: Machine) => String(m.id)

/** Every machine of every cluster, those not in Sentinel first. */
export function Machines({ machines, loading }: { machines: Machine[] | undefined; loading: boolean }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set())
  const [adding, setAdding] = useState<Machine[] | null>(null)
  const [asking, setAsking] = useState<Machine | null>(null)
  const all = machines ?? []
  const client = useQueryClient()
  const ignore = useMutation({
    mutationFn: ({ ids, on }: { ids: number[]; on: boolean }) => api('POST', `/virtualization/machines/${on ? 'ignore' : 'restore'}`, { ids }),
    onSuccess: async () => {
      setPicked(new Set())
      await client.invalidateQueries({ queryKey: ['virt'] })
    },
  })
  const fresh = (m: Machine) => standing(m) === 'new'
  const chosen = all.filter((m) => picked.has(key(m)) && fresh(m))
  const columns: Column<Machine>[] = [
    {
      key: 'name',
      phone: 'title',
      header: 'Machine',
      sortValue: (m) => m.name,
      render: (m) => (
        <>
          <span className="font-medium">{m.name}</span> <span className="tabular-nums text-muted">{m.vmid}</span>
        </>
      ),
    },
    { key: 'status', phone: 'mark', header: 'State', sortValue: (m) => STATUS[m.status].word, render: (m) => (m.gone_at ? <Chip kind="plain">✕ Deleted</Chip> : <Chip kind={STATUS[m.status].chip}>{`${STATUS[m.status].icon} ${STATUS[m.status].word}`}</Chip>) },
    {
      key: 'host',
      header: 'In Sentinel',
      sortValue: (m) => `${STANDINGS[standing(m)].order} ${m.host?.name ?? m.name}`,
      render: (m) =>
        m.host ? (
          <span className="flex items-center gap-2">
            <Link to={`/hosts/${m.host.id}`} className="text-brand hover:underline">
              {m.host.name}
            </Link>
            {m.host.state && m.host.state !== 'up' && m.host.state !== 'none' && <StateBadge of="host" state={m.host.state} />}
          </span>
        ) : m.hidden ? (
          <span className="text-muted">In another site</span>
        ) : m.ignored ? (
          <span className="flex items-center gap-2">
            <span className="text-muted">Ignored</span>
            {mayEdit && (
              <Button size="sm" variant="ghost" aria-label={`Stop ignoring ${m.name}`} onClick={() => ignore.mutate({ ids: [m.id], on: false })}>
                Undo
              </Button>
            )}
          </span>
        ) : m.same ? (
          <span className="flex items-center gap-2">
            <span>{m.same.name}?</span>
            {mayEdit && (
              <Button size="sm" onClick={() => setAsking(m)}>
                Is it the same?
              </Button>
            )}
          </span>
        ) : mayEdit ? (
          <Button size="sm" onClick={() => setAdding([m])}>
            Add
          </Button>
        ) : (
          <span className="text-muted">No</span>
        ),
    },
    { key: 'node', header: 'Node', sortValue: (m) => m.node, render: (m) => m.node },
    { key: 'cpu', header: 'CPU', sortValue: (m) => m.cpu_pct, render: (m) => <Bar percent={m.status === 'running' ? m.cpu_pct : null}>{m.cpus && `of ${m.cpus}`}</Bar> },
    { key: 'memory', header: 'Memory', sortValue: (m) => pct(m.memory_used, m.memory_total), render: (m) => <Bar percent={m.status === 'running' ? pct(m.memory_used, m.memory_total) : null}>{m.memory_total && `of ${bytes(m.memory_total)}`}</Bar> },
    {
      key: 'backup',
      header: 'Last backup',
      sortValue: (m) => m.backup?.at,
      render: (m) =>
        m.backup ? (
          <span className={m.backup.ok ? undefined : 'text-warn'}>
            {!m.backup.ok && <span aria-hidden>▲ </span>}
            {!m.backup.ok && 'Failed '}
            <Time at={m.backup.at} style="relative" />
          </span>
        ) : m.covered === false ? (
          <span className="text-warn">
            <span aria-hidden>▲ </span>No backup job
          </span>
        ) : (
          <span className="text-muted">—</span>
        ),
    },
    { key: 'uptime', header: 'Up for', sortValue: (m) => m.uptime, render: (m) => (m.status === 'running' && m.uptime !== null ? uptime(m.uptime) : '—') },
  ]
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="min-h-0 flex-1">
        <SiftedTable
          label="Machines"
          facets={FACETS}
          search={SEARCH}
          placeholder="Name, ID, address or tag"
          usual={USUAL}
          columns={columns}
          rows={all}
          rowKey={key}
          tight
          loading={loading}
          selection={mayEdit && all.some(fresh) ? { selected: picked, onChange: setPicked, nameOf: (m) => m.name, can: fresh } : undefined}
          empty={<EmptyState title="No machines yet">Virtual machines and containers show here once a hypervisor was read.</EmptyState>}
        />
      </div>
      {chosen.length > 0 && (
        <div className="flex flex-wrap items-center justify-end gap-3 text-sm">
          <span className="tabular-nums">{chosen.length} selected</span>
          <Button size="sm" variant="ghost" onClick={() => setPicked(new Set())}>
            Unselect all
          </Button>
          <Button size="sm" busy={ignore.isPending} onClick={() => ignore.mutate({ ids: chosen.slice(0, MOST).map((m) => m.id), on: true })}>
            Ignore
          </Button>
          <Button size="sm" variant="primary" onClick={() => setAdding(chosen.slice(0, MOST))}>
            Add {count(Math.min(chosen.length, MOST), 'machine')}
          </Button>
        </div>
      )}
      <FormError error={ignore.error} />
      {adding && (
        <AddMachinesDialog
          machines={adding}
          onClose={() => {
            setAdding(null)
            setPicked(new Set())
          }}
        />
      )}
      {asking?.same && (
        <SameDialog
          what="machines"
          id={asking.id}
          name={asking.name}
          host={asking.same}
          by={asking.same.by}
          facts={[
            [`In ${asking.cluster.name}`, `${KIND[asking.kind]} ${asking.vmid}, on ${asking.node}`],
            ['Address', asking.addresses.join(', ') || 'Not known'],
          ]}
          onClose={() => setAsking(null)}
        />
      )}
    </div>
  )
}
