import { useState, type ReactNode } from 'react'
import { Link, useParams, useSearchParams } from 'react-router'
import { useCrumb } from '../app/crumb'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { useWindow } from '../graphs/use-window'
import { BandChart } from '../latency/BandChart'
import { Key } from '../latency/Strip'
import { LATENCY_SPANS, lossText, summary, useLatency } from '../latency/latency'
import { ServiceDialog } from '../service/ServiceDialog'
import { useService } from '../service/service'
import { formatValue } from '../status/graph'
import type { ServiceState } from '../status/states'
import { StateBadge } from '../status/StateBadge'
import { SpanPicker } from '../status/SpanPicker'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { Button, buttonClass, cx } from '../ui'

const time = (v: number | null | undefined) => (v === null || v === undefined ? '—' : formatValue(v, 'ms'))

/** One latency target, over any time. */
export function LatencyTarget() {
  const { id = '' } = useParams()
  const me = useMe()
  const zone = useTimeZone()
  const [params, setParams] = useSearchParams()
  const [editing, setEditing] = useState(false)
  const service = Number(id) || 0
  const asked = Number(params.get('hours'))
  const hours = LATENCY_SPANS.some((s) => s.hours === asked) ? asked : 24
  const [a, b] = [Number(params.get('from')), Number(params.get('to'))]
  const between: [number, number] | null = a > 0 && b > a ? [a, b] : null
  const [from, to] = useWindow(hours, between)
  const data = useLatency(service, from, to)
  const target = data.data?.targets[0]
  const edited = useService(service, editing)
  useCrumb(target?.name)
  if (!target)
    return data.isError ? (
      <ErrorState error={data.error} what="the latency target" onRetry={() => void data.refetch()} full>
        <Link to="/latency" className={buttonClass()}>
          All targets
        </Link>
      </ErrorState>
    ) : (
      <Loading full />
    )
  const s = summary(target.points)
  const l = target.limits
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title={target.name}
        detail={
          <>
            {target.address} · {target.circuit ?? 'on'}{target.circuit && ' · on'}{' '}
            <Link to={`/hosts/${target.host_id}`} className="text-brand hover:underline">
              {target.host}
            </Link>
          </>
        }
        actions={
          <>
            <SpanPicker hours={between ? null : hours} spans={LATENCY_SPANS} onChange={(h) => setParams(h === 24 ? {} : { hours: String(h) }, { replace: true })} />
            {can(me, 'tools.use') && target.address && (
              <Link to={`/tools/network?${new URLSearchParams({ tool: 'mtr', target: target.address })}`} className={buttonClass()}>
                MTR
              </Link>
            )}
            <Link to={`/services/${target.id}`} className={buttonClass()}>
              Service
            </Link>
          </>
        }
      />
      <section aria-label="Graph" className="flex flex-1 flex-col rounded-xl border border-line bg-surface lg:min-h-0">
        <div className="flex flex-wrap items-start gap-x-10 gap-y-3 px-5 pb-2 pt-4">
          {target.status && <StateBadge of="service" state={target.status.toLowerCase() as ServiceState} soft={target.status_type === 'soft'} />}
          <dl className="flex flex-wrap gap-x-10 gap-y-3">
            <Fact label="Now" bad={target.now?.typical === null}>
              {target.now && target.now.typical === null ? '✕ No answer' : time(target.now?.typical)}
            </Fact>
            <Fact label="Best">{time(s.best)}</Fact>
            <Fact label="Typical">{time(s.typical)}</Fact>
            <Fact label="Worst">{time(s.worst)}</Fact>
            <Fact label="Jitter">{time(s.jitter)}</Fact>
            <Fact label="Lost" bad={!!s.lost}>
              {s.lost ? '✕ ' : ''}
              {lossText(s.lost)}
            </Fact>
          </dl>
          <div className="ml-auto self-center">
            <Key />
          </div>
        </div>
        {between && (
          <p className="px-5 text-sm text-muted">
            {formatTime(new Date(from * 1000), zone, 'short')} to {formatTime(new Date(to * 1000), zone, 'short')}{' '}
            <button type="button" className="ml-2 text-brand hover:underline" onClick={() => setParams({}, { replace: true })}>
              Back to the last 24 hours
            </button>
          </p>
        )}
        <div className="flex min-h-72 flex-1 flex-col px-3 pb-2">
          {target.points.length > 0 ? (
            <BandChart points={target.points} from={from} to={to} step={data.data?.step ?? 60} onZoom={(x, y) => setParams({ from: String(x), to: String(y) })} />
          ) : (
            <p className="m-auto text-sm text-muted">{target.status ? 'Nothing was measured in this time.' : 'The first minute is being measured.'}</p>
          )}
        </div>
        {l && (
          <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 border-t border-line px-5 py-3 text-sm">
            <h2 className="font-semibold">Alerts</h2>
            <p className="text-muted">
              Warning when {l.warn_loss_pct}% is lost or the typical time is {l.warn_rtt_ms} ms; critical at {l.crit_loss_pct}% or {l.crit_rtt_ms} ms. It has to last a few minutes.
            </p>
            {can(me, 'inventory.edit') && (
              <Button size="sm" className="ml-auto" onClick={() => setEditing(true)}>
                Change
              </Button>
            )}
          </div>
        )}
      </section>
      {editing && edited.data && <ServiceDialog host={target.host_id} service={edited.data} onClose={() => setEditing(false)} />}
    </div>
  )
}

function Fact({ label, bad, children }: { label: string; bad?: boolean; children: ReactNode }) {
  return (
    <div>
      <dt className="text-xs text-muted">{label}</dt>
      <dd className={cx('text-lg font-semibold tabular-nums', bad && 'text-crit')}>{children}</dd>
    </div>
  )
}
