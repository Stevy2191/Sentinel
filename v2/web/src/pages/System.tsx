import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { bytes, HEARTBEAT, rate, STATE, uptime, type SystemHealth } from '../system/health'
import { PlaceCard } from '../system/PlaceCard'
import { CheckTiles, DatabaseTile, MachineTiles, Tile } from '../system/Tiles'
import { Time } from '../time/Time'
import { Card } from '../ui'
import { Chip } from '../ui/Chip'

/** How Sentinel itself is doing. */
export function System() {
  const health = useQuery({ queryKey: ['system-health'], queryFn: ({ signal }) => api<SystemHealth>('GET', '/system/health', undefined, signal), refetchInterval: 15_000 })
  const h = health.data
  return (
    <div className="space-y-4">
      <PageHeader title="System health" detail={h ? `Sentinel ${h.version} · up ${uptime(h.uptime_seconds)}` : 'How Sentinel itself is doing.'} />
      {/* What was read last stays, with the reason it is no longer fresh. */}
      {health.isError && <ErrorState error={health.error} what="how Sentinel is doing" onRetry={() => void health.refetch()} />}
      {health.isPending && <div className="h-96 animate-pulse rounded-xl bg-surface" />}
      {h && <Health h={h} />}
    </div>
  )
}

function Health({ h }: { h: SystemHealth }) {
  const me = useMe()
  const refused = h.intake?.refused ?? 0
  const beat = HEARTBEAT[h.heartbeat.state]
  return (
    <>
      <dl className="grid grid-cols-2 gap-3 sm:gap-4 md:grid-cols-3">
        <MachineTiles h={h} />
      </dl>
      <dl className="grid grid-cols-2 gap-3 sm:gap-4 xl:grid-cols-4">
        <CheckTiles h={h} />
        <Tile name="Results per minute" value={rate(h.results_per_minute)}>
          {refused === 0 ? 'None refused' : `▲ ${refused.toLocaleString('en-US')} refused since the start`}
        </Tile>
        <DatabaseTile h={h} />
      </dl>
      <div className="grid items-start gap-4 xl:grid-cols-2">
        <section aria-labelledby="parts" className="min-w-0 rounded-lg light-edge bg-surface">
          <h2 id="parts" className="px-5 pb-2 pt-4 font-semibold">
            Parts
          </h2>
          <table className="w-full text-sm" aria-labelledby="parts">
            <thead className="sr-only">
              <tr>
                <th>Part</th>
                <th>State</th>
                <th>Detail</th>
              </tr>
            </thead>
            <tbody>
              {h.components.map((c) => (
                <tr key={c.part} className="border-t border-line/60">
                  <td className="py-2.5 pl-5 pr-3 sm:whitespace-nowrap">{c.part}</td>
                  <td className="px-3 py-2.5">
                    <Chip kind={STATE[c.state].kind}>
                      {STATE[c.state].icon} {STATE[c.state].name}
                    </Chip>
                  </td>
                  <td className="py-2.5 pl-3 pr-5 [overflow-wrap:anywhere]">{c.detail}</td>
                </tr>
              ))}
              <tr className="border-t border-line/60">
                <td className="py-2.5 pl-5 pr-3 sm:whitespace-nowrap">Heartbeat</td>
                <td className="px-3 py-2.5">
                  <Chip kind={beat.kind}>
                    {beat.icon} {beat.name}
                  </Chip>
                </td>
                <td className="py-2.5 pl-3 pr-5 [overflow-wrap:anywhere]">
                  {h.heartbeat.state === 'off' ? (
                    <>
                      Nobody notices when this server goes down.{' '}
                      <Link to="/admin/settings" className="text-brand hover:underline">
                        Set it up
                      </Link>
                    </>
                  ) : (
                    (h.heartbeat.error ??
                    (h.heartbeat.last_sent ? (
                      <>
                        Last one <Time at={h.heartbeat.last_sent} style="relative" />
                      </>
                    ) : (
                      'The first one goes out within a minute'
                    )))
                  )}
                </td>
              </tr>
            </tbody>
          </table>
        </section>
        <div className="grid min-w-0 gap-4">
        <Card title="Storage">
          <dl className="grid grid-cols-[9rem_1fr] gap-x-4 gap-y-2 text-sm">
            <Row name="Database">{bytes(h.storage.database_bytes)}</Row>
            <Row name="Measurements">{bytes(h.storage.metrics_bytes)}</Row>
            <Row name="A year from now">{h.storage.growth_per_day === null ? 'Known after a day' : `About ${bytes(Math.max(h.storage.database_bytes, h.storage.database_bytes + h.storage.growth_per_day * 365))} at this pace, before old data is compressed`}</Row>
            <Row name="Read from memory">{h.storage.cache_hit_pct === null ? 'Not known yet' : `${h.storage.cache_hit_pct.toFixed(1)}%`}</Row>
          </dl>
          <p className="mt-3 text-sm text-muted">
            How long data is kept is in{' '}
            <Link to="/admin/settings" className="text-brand hover:underline">
              Settings
            </Link>
            .
          </p>
        </Card>
        {me.access.scope.length === 0 && <PlaceCard />}
        </div>
      </div>
      {h.host_id !== null && (
        <p className="text-sm text-muted">
          Sentinel watches itself: each part is also a service on{' '}
          <Link to={`/hosts/${h.host_id}`} className="text-brand hover:underline">
            its own host
          </Link>
          , which opens a problem when one struggles.
        </p>
      )}
    </>
  )
}

function Row({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted">{name}</dt>
      <dd>{children}</dd>
    </>
  )
}
