import { useState } from 'react'
import { Link, useParams, useSearchParams } from 'react-router'
import { useCrumb } from '../app/crumb'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { useWindow } from '../graphs/use-window'
import { BandChart } from '../latency/BandChart'
import { Key } from '../latency/Strip'
import { RouteSteps } from '../outside/RouteSteps'
import { ROUTE_SPANS, moments, useRouteFound, useRouteHistory, type RouteChange } from '../outside/route'
import { SpanPicker } from '../status/SpanPicker'
import { Time } from '../time/Time'
import { Button, buttonClass, cx } from '../ui'

const iso = (s: number) => new Date(s * 1000).toISOString()

function Router({ address, name }: { address: string; name: string | null }) {
  return (
    <span className="break-words">
      <span className="font-mono text-[13px]">{address}</span> {name && <span className="text-xs text-muted">{name}</span>}
    </span>
  )
}

function Change({ change: c }: { change: RouteChange }) {
  return (
    <span className="mt-1 grid grid-cols-[3.5rem_1fr] gap-x-2 text-sm">
      <span className="text-muted">Step {c.step}</span>
      <span>
        <span className="text-xs text-muted">was </span>
        <Router address={c.before} name={c.before_name} />
        <br />
        <span className="text-xs text-muted">now </span>
        <Router address={c.now} name={c.now_name} />
      </span>
    </span>
  )
}

/** The way to an outside service, over time. */
export function OutsideRoute() {
  const { host = '' } = useParams()
  const id = Number(host) || 0
  const me = useMe()
  const [params, setParams] = useSearchParams()
  const asked = Number(params.get('hours'))
  const hours = ROUTE_SPANS.some((s) => s.hours === asked) ? asked : 24
  const [from, to] = useWindow(hours, null)
  // Without a choice, the latest one, also when a newer one comes.
  const [picked, setPicked] = useState<number | null>(null)
  const history = useRouteHistory(id, hours)
  const h = history.data
  const latest = h?.points.at(-1)?.route
  const found = useRouteFound(id, picked ?? latest)
  useCrumb(h?.host.name)
  if (!h)
    return history.isError ? (
      <ErrorState error={history.error} what="the route" onRetry={() => void history.refetch()} full>
        <Link to="/outside" className={buttonClass()}>
          All outside services
        </Link>
      </ErrorState>
    ) : (
      <Loading full />
    )
  const changed = moments(h.changes)
  const route = found.data
  const at = route ? h.points.findIndex((p) => p.at >= route.at) : -1
  const [earlier, later] = [h.points[(at < 0 ? h.points.length : at) - 1], at < 0 ? undefined : h.points[at + 1]]
  const nothing = h.points.length === 0
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title={`Route to ${h.host.name}`}
        detail={h.followed ? 'Followed every 10 minutes from the Sentinel server' : 'No longer followed'}
        actions={
          <>
            <SpanPicker
              hours={hours}
              spans={ROUTE_SPANS}
              onChange={(n) => {
                setPicked(null)
                setParams(n === 24 ? {} : { hours: String(n) }, { replace: true })
              }}
            />
            {can(me, 'tools.use') && route && (
              <Link to={`/tools/network?${new URLSearchParams({ tool: 'mtr', target: route.address })}`} className={buttonClass()}>
                MTR
              </Link>
            )}
            <Link to={`/hosts/${id}`} className={buttonClass()}>
              Host
            </Link>
          </>
        }
      />
      {h.error && (
        <p role="status" className="break-words rounded-lg border border-warn/50 bg-warn/10 px-4 py-3 text-sm">
          ▲ The last try found no route. {h.error}
        </p>
      )}
      <section aria-label="Graph" className="flex flex-1 flex-col rounded-xl border border-line bg-surface lg:min-h-80">
        <div className="flex flex-wrap items-center gap-x-6 gap-y-1 px-5 pt-3 text-sm">
          {!nothing && !h.end_answers && <p>The service itself does not answer these packets. This is the last router that does.</p>}
          <div className="ml-auto flex flex-wrap items-center gap-x-4 gap-y-1">
            <Key lost={h.end_answers} />
            <span className="text-xs text-muted">
              <span aria-hidden className="text-warn">
                ⇄
              </span>{' '}
              route changed
            </span>
          </div>
        </div>
        <div className="flex min-h-72 flex-1 flex-col px-3 pb-2">
          {nothing ? (
            <p className="m-auto text-sm text-muted">{h.followed ? 'Nothing found in this time. The first route takes a few minutes.' : 'Nothing found in this time.'}</p>
          ) : (
            <BandChart
              points={h.points.map((p) => ({ ...p, jitter: null }))}
              from={from}
              to={to}
              step={h.step}
              marks={changed.map((m) => ({ at: m.at, title: 'The route changed' }))}
              picked={picked === null ? undefined : route?.at}
              onPick={(p) => setPicked(h.points.find((q) => q.at === p.at)?.route ?? null)}
            />
          )}
        </div>
      </section>
      {!nothing && (
        <div className="grid gap-4 lg:min-h-0 lg:flex-1 lg:grid-cols-[minmax(0,1fr)_22rem]">
          <section aria-label="Route" className="flex min-w-0 flex-col rounded-xl border border-line bg-surface lg:min-h-0">
            <div className="flex min-h-12 flex-wrap items-center gap-x-3 gap-y-1 border-b border-line px-5 py-2">
              <h2 className="font-semibold">{picked === null ? 'Latest route' : 'Route'}</h2>
              {route && (
                <span className="text-sm text-muted">
                  <Time at={iso(route.at)} /> to <span className="font-mono text-[13px]">{route.address}</span>
                  {!route.reached && ', not reached'}
                </span>
              )}
              <span className="ml-auto flex gap-1">
                {picked !== null && (
                  <Button size="sm" onClick={() => setPicked(null)}>
                    Latest
                  </Button>
                )}
                <Button size="sm" aria-label="Earlier route" disabled={!earlier} onClick={() => earlier && setPicked(earlier.route)}>
                  ‹
                </Button>
                <Button size="sm" aria-label="Later route" disabled={!later} onClick={() => later && setPicked(later.route)}>
                  ›
                </Button>
              </span>
            </div>
            <div className="overflow-auto lg:min-h-0 lg:flex-1">
              {route ? <RouteSteps route={route} /> : found.isError ? <p className="px-5 py-4 text-sm">{found.error.message}</p> : <p className="px-5 py-4 text-sm text-muted">Loading…</p>}
            </div>
          </section>
          <section aria-label="Changes" className="flex min-w-0 flex-col rounded-xl border border-line bg-surface lg:min-h-0">
            <h2 className="flex min-h-12 items-center border-b border-line px-5 font-semibold">Changes</h2>
            {changed.length === 0 ? (
              <p className="px-5 py-4 text-sm text-muted">The route stayed the same.</p>
            ) : (
              <ul className="overflow-auto lg:min-h-0 lg:flex-1">
                {changed.map((m) => (
                  <li key={m.route} className="border-b border-line/60 last:border-0">
                    <button type="button" aria-pressed={picked === m.route} onClick={() => setPicked(m.route)} className={cx('block w-full px-5 py-2.5 text-left hover:bg-raised', picked === m.route && 'bg-raised')}>
                      <span className="text-sm font-medium">
                        <Time at={iso(m.at)} />
                      </span>
                      {m.changes.map((c) => (
                        <Change key={c.step} change={c} />
                      ))}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
      )}
    </div>
  )
}
