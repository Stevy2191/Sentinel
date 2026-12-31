import { useState } from 'react'
import { Link, useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { AddTarget } from '../latency/AddTarget'
import { TargetActions } from '../latency/TargetActions'
import { Key, Strip } from '../latency/Strip'
import { LATENCY_SPANS, lossText, summary, useLatencyList, type LatencyList, type LatencyTarget } from '../latency/latency'
import { SiftedTable } from '../list/SiftedTable'
import { withParam } from '../list/address'
import type { Facet } from '../list/sift'
import { formatValue } from '../status/graph'
import { SERVICE_STATES, type ServiceState } from '../status/states'
import { StateBadge } from '../status/StateBadge'
import { SpanPicker } from '../status/SpanPicker'
import { Button, type Column } from '../ui'
import { Chip } from '../ui/Chip'

const time = (v: number | null | undefined) => (v === null || v === undefined ? '—' : formatValue(v, 'ms'))

/** As its badge says. */
const stateOf = (t: LatencyTarget): ServiceState => (t.state === 'enabled' ? ((t.status ?? 'PENDING').toLowerCase() as ServiceState) : t.state)
const FACETS: Facet<LatencyTarget>[] = [
  { key: 'state', label: 'State', of: (t) => ({ key: stateOf(t), name: SERVICE_STATES[stateOf(t)].word }) },
  { key: 'host', label: 'Host', of: (t) => ({ key: String(t.host_id), name: t.host }) },
]
const SEARCH = (t: LatencyTarget) => [t.name, t.address, t.circuit, t.host]

function columns(list: LatencyList | undefined, hours: number, mayEdit: boolean): Column<LatencyTarget>[] {
  const span = LATENCY_SPANS.find((s) => s.hours === hours)
  return [
    {
      key: 'name',
      header: 'Target',
      sortValue: (t) => t.name.toLowerCase(),
      render: (t) => (
        <>
          <Link to={`/latency/${t.id}${hours === 24 ? '' : `?hours=${hours}`}`} className="font-medium text-brand hover:underline">
            {t.name}
          </Link>
          <span className="block text-xs text-muted">{t.circuit ?? `On ${t.host}`}</span>
          {t.state !== 'enabled' ? (
            <span className="mt-1 block">
              <Chip kind="plain">{t.state === 'paused' ? 'Paused' : 'Disabled'}</Chip>
            </span>
          ) : (
            t.status && t.status !== 'OK' && (
              <span className="mt-1 block">
                <StateBadge of="service" state={t.status.toLowerCase() as ServiceState} soft={t.status_type === 'soft'} />
              </span>
            )
          )}
        </>
      ),
    },
    { key: 'address', header: 'Address', sortValue: (t) => t.address, render: (t) => <span className="block min-w-36 break-all font-mono text-[13px]">{t.address ?? '—'}</span> },
    { key: 'now', header: 'Now', sortValue: (t) => t.now?.typical ?? -1, render: (t) => <span className="whitespace-nowrap tabular-nums">{t.now && t.now.typical === null ? <span className="text-crit">✕ No answer</span> : time(t.now?.typical)}</span> },
    {
      key: 'lost',
      header: 'Lost',
      sortValue: (t) => summary(t.points).lost ?? -1,
      render: (t) => {
        const { lost } = summary(t.points)
        return <span className={lost ? 'whitespace-nowrap font-medium tabular-nums text-crit' : 'tabular-nums'}>{lost ? `✕ ${lossText(lost)}` : lossText(lost)}</span>
      },
    },
    { key: 'jitter', header: 'Jitter', sortValue: (t) => summary(t.points).jitter ?? -1, render: (t) => <span className="whitespace-nowrap tabular-nums">{time(summary(t.points).jitter)}</span> },
    { key: 'graph', header: span ? `The ${span.name}` : 'Graph', width: 'w-1/2', phone: 'wide', render: (t) => <div className="min-w-64">{list && <Strip name={t.name} points={t.points} step={list.step} from={list.from} to={list.to} />}</div> },
    ...(mayEdit ? [{ key: 'actions', header: '', align: 'right' as const, render: (t: LatencyTarget) => <div className="flex justify-end"><TargetActions target={t} small /></div> }] : []),
  ]
}

/** 20 pings a minute to each target, as bands of best to worst. */
export function Latency() {
  const me = useMe()
  const [params, setParams] = useSearchParams()
  const [adding, setAdding] = useState(false)
  const asked = Number(params.get('hours'))
  const hours = LATENCY_SPANS.some((s) => s.hours === asked) ? asked : 24
  const list = useLatencyList(hours)
  const mayEdit = can(me, 'inventory.edit')
  const add = mayEdit && (
    <Button variant="primary" onClick={() => setAdding(true)}>
      + Target
    </Button>
  )
  if (list.isError && !list.data) return <ErrorState error={list.error} what="the latency targets" onRetry={() => void list.refetch()} full />
  const none = list.data?.targets.length === 0
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Latency"
        detail="20 pings a minute to each"
        actions={
          <>
            <SpanPicker hours={hours} spans={LATENCY_SPANS} onChange={(h) => setParams(withParam('hours', h === 24 ? null : String(h)), { replace: true })} />
            {!none && add}
          </>
        }
      />
      {none ? (
        <EmptyState title="No targets yet" action={add || undefined}>
          See how fast your internet lines, sites and services answer, and when packets get lost.
        </EmptyState>
      ) : (
        <>
          <div className="min-h-80 flex-1">
            <SiftedTable label="Latency targets" facets={FACETS} search={SEARCH} placeholder="Target, address or host" columns={columns(list.data, hours, mayEdit)} rows={list.data?.targets ?? []} rowKey={(t) => String(t.id)} loading={list.isPending} />
          </div>
          <Key lost />
        </>
      )}
      {adding && <AddTarget onClose={() => setAdding(false)} />}
    </div>
  )
}
