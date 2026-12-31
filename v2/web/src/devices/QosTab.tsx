import { useState } from 'react'
import { Link } from 'react-router'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { bits } from '../status/graph'
import { Checkbox, cx, type Column } from '../ui'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { AlertsButton } from './AlertsButton'
import { DayArea } from './DayArea'
import { percent, useQos, type QosClass } from './ip-sla'
import { useWatch } from './watching'

const FACETS: Facet<QosClass>[] = [
  { key: 'port', label: 'Port', of: (c) => ({ key: c.port, name: c.port }) },
  { key: 'way', label: 'Way', of: (c) => ({ key: c.direction, name: c.direction === 'out' ? 'Out' : 'In' }) },
  { key: 'class', label: 'Class', of: (c) => ({ key: c.class, name: c.class }) },
]
const SEARCH = (c: QosClass) => [c.port, c.description, c.class]

/** The QoS classes of a switch or router, by port, and what they drop. */
export function QosTab({ host }: { host: number }) {
  const all = useQos(host)
  const mayEdit = can(useMe(), 'inventory.edit')
  const watch = useWatch(host, 'qos_dropped_pct')
  const [only, setOnly] = useState(false)
  if (!all.data && all.isError) return <ErrorState error={all.error} what="the QoS classes" onRetry={() => void all.refetch()} />
  const classes = all.data?.classes ?? []
  if (all.data && classes.length === 0) return <EmptyState title="No QoS classes">No port of this device has a QoS policy.</EmptyState>
  const drops = classes.filter((c) => c.dropped_pct)
  const rows = only ? drops : classes
  const columns: Column<QosClass>[] = [
    {
      key: 'port',
      header: 'Port',
      sortValue: (c) => c.port,
      render: (c) => (
        <>
          {c.port_id !== null ? (
            <Link to={`/hosts/${host}/ports/${c.port_id}`} className="font-medium text-brand hover:underline">
              {c.port}
            </Link>
          ) : (
            <span className="font-medium">{c.port}</span>
          )}
          {c.description && <span className="block text-xs text-muted">{c.description}</span>}
        </>
      ),
    },
    { key: 'direction', header: 'Way', sortValue: (c) => c.direction, render: (c) => (c.direction === 'out' ? '↑ Out' : '↓ In') },
    {
      key: 'class',
      header: 'Class',
      sortValue: (c) => c.class.toLowerCase(),
      render: (c) => (c.service_id !== null ? <Link to={`/services/${c.service_id}`} className="break-words text-brand hover:underline">{c.class}</Link> : <span className="break-words">{c.class}</span>),
    },
    { key: 'day', header: 'Traffic, 24 hours', phone: 'wide', width: 'w-1/3', render: (c) => <DayArea name={c.instance} points={c.day} until={all.dataUpdatedAt} most={bits} /> },
    { key: 'bps', header: 'Now', align: 'right', sortValue: (c) => c.bps ?? -1, render: (c) => <span className={cx('whitespace-nowrap tabular-nums', !c.bps && 'text-muted')}>{c.bps ? bits(c.bps) : '—'}</span> },
    {
      key: 'dropped',
      header: 'Dropped',
      align: 'right',
      sortValue: (c) => c.dropped_pct ?? -1,
      render: (c) => <span className={cx('whitespace-nowrap tabular-nums', c.dropped_pct ? 'font-medium text-warn' : 'text-muted')}>{c.dropped_pct === null ? '—' : c.dropped_pct ? `▲ ${percent(c.dropped_pct)}` : '0%'}</span>,
    },
    { key: 'alerts', header: 'Alerts', render: (c) => <AlertsButton item={c} instance={c.instance} watch={watch} mayEdit={mayEdit} /> },
  ]
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-6 gap-y-2 text-sm">
        <Checkbox label={`Only what drops traffic now (${drops.length})`} checked={only} onChange={(e) => setOnly(e.target.checked)} />
        {all.data?.more && <span className="text-muted">This device has more classes than Sentinel reads. What goes out comes first.</span>}
      </div>
      {watch.isError && <FormError error={watch.error} />}
      <div className="lg:h-[max(24rem,calc(100dvh-17rem))]">
        <SiftedTable facets={FACETS} search={SEARCH} placeholder="Port or class" label="QoS classes" columns={columns} rows={rows} rowKey={(c) => c.instance} loading={all.isPending} empty={only ? 'Nothing is dropped right now.' : undefined} />
      </div>
    </div>
  )
}
