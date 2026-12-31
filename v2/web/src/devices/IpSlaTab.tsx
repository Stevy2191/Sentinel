import { Link } from 'react-router'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { formatValue } from '../status/graph'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Time } from '../time/Time'
import { cx, type Column } from '../ui'
import { AlertsButton } from './AlertsButton'
import { DayArea } from './DayArea'
import { lookOf, percent, useIpSla, type SlaOperation } from './ip-sla'
import { isWatched, useWatch } from './watching'

const ms = (v: number) => formatValue(v, 'ms')

const RESULTS = { ok: 'OK', warn: 'Warning', bad: 'Failed', none: 'No result' }
const FACETS: Facet<SlaOperation>[] = [
  { key: 'state', label: 'State', of: (o) => ({ key: lookOf(o), name: RESULTS[lookOf(o)] }) },
  { key: 'kind', label: 'Kind', none: 'Not known', of: (o) => (o.kind ? { key: o.kind, name: o.kind } : null) },
]
const SEARCH = (o: SlaOperation) => [o.name, o.target, o.kind]

/** What a Cisco device measures by itself. */
export function IpSlaTab({ host }: { host: number }) {
  const all = useIpSla(host)
  const mayEdit = can(useMe(), 'inventory.edit')
  const watch = useWatch(host, 'sla_state')
  if (!all.data && all.isError) return <ErrorState error={all.error} what="the IP SLA operations" onRetry={() => void all.refetch()} />
  const rows = all.data ?? []
  if (all.data && rows.length === 0) return <EmptyState title="No IP SLA operations">None are set up on this device.</EmptyState>
  const number = (n: number | null, text: (n: number) => string, bad = false) => (n === null ? <span className="text-muted">—</span> : <span className={cx('whitespace-nowrap tabular-nums', bad && 'font-medium text-crit')}>{bad ? `✕ ${text(n)}` : text(n)}</span>)
  const columns: Column<SlaOperation>[] = [
    { key: 'state', header: 'State', phone: 'mark', sortValue: (o) => ['bad', 'warn', 'none', 'ok'].indexOf(lookOf(o)), render: (o) => <State operation={o} /> },
    {
      key: 'name',
      phone: 'title',
      header: 'Operation',
      sortValue: (o) => o.name.toLowerCase(),
      render: (o) => (
        <>
          {o.service_id !== null ? (
            <Link to={`/services/${o.service_id}`} className="font-medium text-brand hover:underline">
              {o.name}
            </Link>
          ) : (
            <span className="font-medium">{o.name}</span>
          )}
          <span className="block whitespace-nowrap text-xs text-muted">{[o.kind, o.every_seconds && `every ${o.every_seconds} s`].filter(Boolean).join(', ')}</span>
        </>
      ),
    },
    { key: 'target', header: 'To', sortValue: (o) => o.target, render: (o) => <span className="block min-w-28 break-all font-mono text-[13px]">{o.target ?? '—'}</span> },
    { key: 'rtt', header: 'Time', align: 'right', sortValue: (o) => o.rtt_ms ?? -1, render: (o) => number(o.rtt_ms, ms) },
    { key: 'jitter', header: 'Jitter', align: 'right', sortValue: (o) => o.jitter_ms ?? -1, render: (o) => number(o.jitter_ms, ms) },
    { key: 'loss', header: 'Lost', align: 'right', sortValue: (o) => o.loss_pct ?? -1, render: (o) => number(o.loss_pct, percent, !!o.loss_pct) },
    { key: 'mos', header: 'Call quality', align: 'right', sortValue: (o) => o.mos ?? -1, render: (o) => <span title={o.mos === null ? undefined : 'MOS, from 1 (bad) to 5'}>{number(o.mos, (n) => n.toFixed(1))}</span> },
    { key: 'day', header: 'Time, 24 hours', phone: 'wide', width: 'w-1/5', render: (o) => <DayArea name={o.name} points={o.day} until={all.dataUpdatedAt} most={ms} /> },
    { key: 'since', header: 'Since', sortValue: (o) => o.since ?? 0, render: (o) => (o.since && isWatched(o) ? <Time at={o.since} style="relative" /> : <span className="text-muted">—</span>) },
    { key: 'alerts', header: 'Alerts', sortValue: (o) => (isWatched(o) ? 0 : 1), render: (o) => <AlertsButton item={o} instance={o.name} watch={watch} mayEdit={mayEdit} /> },
  ]
  return (
    <div className="flex flex-col gap-3">
      {watch.isError && <FormError error={watch.error} />}
      <div className="lg:h-[max(24rem,calc(100dvh-15rem))]">
        <SiftedTable facets={FACETS} search={SEARCH} placeholder="Operation or address" label="IP SLA operations" columns={columns} rows={rows} rowKey={(o) => o.name} loading={all.isPending} />
      </div>
    </div>
  )
}

const LOOKS = { ok: ['✓', 'bg-ok/15 text-ok', ''], warn: ['▲', 'bg-warn/15 text-warn', 'Warning'], bad: ['✕', 'bg-crit/15 text-crit', 'Failed'], none: ['', 'bg-raised text-muted', ''] } as const

function State({ operation }: { operation: SlaOperation }) {
  const [icon, tone, word] = LOOKS[lookOf(operation)]
  return (
    <>
      <span className={cx('inline-flex items-center gap-1.5 whitespace-nowrap rounded px-2 py-0.5 text-[13px] font-medium', tone)}>
        {icon && <span aria-hidden>{icon}</span>}
        {word || operation.says}
      </span>
      {word && <span className="mt-1 block min-w-28 text-xs text-muted">{operation.says}</span>}
    </>
  )
}
