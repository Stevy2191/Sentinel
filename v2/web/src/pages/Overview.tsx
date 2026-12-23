import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { LIVE } from '../live/live'
import { GettingStarted } from '../overview/GettingStarted'
import { HoverGraph } from '../status/HoverGraph'
import { StateBadge } from '../status/StateBadge'
import type { HostStatus, PageOf, ServiceStatus } from '../status/types'
import { Time } from '../time/Time'
import { Card, cx } from '../ui'

const FEW = 10
const NOT_UP = 'down,unreachable'
const TROUBLE = 'critical,warning,unknown'

function usePageOf<T>(path: string) {
  return useQuery({ queryKey: ['overview', path], queryFn: ({ signal }) => api<PageOf<T>>('GET', path, undefined, signal), meta: LIVE })
}

const count = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`

/** Is everything all right, and if not, what is wrong? */
export function Overview() {
  const down = usePageOf<HostStatus>(`/status/hosts?state=${NOT_UP}&limit=${FEW}`)
  const trouble = usePageOf<ServiceStatus>(`/status/services?state=${TROUBLE}&limit=${FEW}`)
  const hosts = usePageOf<HostStatus>('/status/hosts?limit=1')
  const services = usePageOf<ServiceStatus>('/status/services?limit=1')
  const failed = [down, trouble, hosts, services].find((q) => q.isError && !q.data)
  const loaded = down.data && trouble.data && hosts.data && services.data
  return (
    <div className="grid gap-5">
      <PageHeader title="Overview" detail={loaded && `${count(hosts.data.total, 'host')}, ${count(services.data.total, 'service')}`} />
      <GettingStarted />
      {failed ? (
        <ErrorState error={failed.error} what="the overview" onRetry={() => void failed.refetch()} />
      ) : !loaded ? (
        <div className="h-40 animate-pulse rounded-xl bg-raised" />
      ) : (
        <>
          <Verdict down={down.data.total} trouble={trouble.data.total} hosts={hosts.data.total} />
          {down.data.total > 0 && (
            <Card title="Hosts that are not up" detail={shown(down.data)} actions={<More to={`/hosts?state=${NOT_UP}`} />}>
              <Rows label="Hosts that are not up">
                {down.data.items.map((h) => (
                  <Row key={h.id} badge={<StateBadge of="host" state={h.state} soft={h.soft} services={h.services} />} since={h.since} output={h.output}>
                    <HoverGraph of={{ host: h.id }}>
                      <Link to={`/hosts/${h.id}`} className="font-medium text-brand hover:underline">
                        {h.name}
                      </Link>
                    </HoverGraph>
                    {h.site && <span className="text-muted"> at {h.site.name}</span>}
                  </Row>
                ))}
              </Rows>
            </Card>
          )}
          {trouble.data.total > 0 && (
            <Card title="Services in trouble" detail={shown(trouble.data)} actions={<More to={`/services?state=${TROUBLE}`} />}>
              <Rows label="Services in trouble">
                {trouble.data.items.map((s) => (
                  <Row key={s.id} badge={<StateBadge of="service" state={s.state} soft={s.soft} />} since={s.since} output={s.output}>
                    <HoverGraph of={{ service: s.id }}>
                      <Link to={`/services/${s.id}`} className="font-medium text-brand hover:underline">
                        {s.name}
                      </Link>
                    </HoverGraph>
                    <span className="text-muted">
                      {' on '}
                      <Link to={`/hosts/${s.host.id}`} className="hover:text-fg hover:underline">
                        {s.host.name}
                      </Link>
                    </span>
                  </Row>
                ))}
              </Rows>
            </Card>
          )}
        </>
      )}
    </div>
  )
}

const shown = (p: PageOf<unknown>) => (p.total > p.items.length ? `the worst ${p.items.length} of ${p.total.toLocaleString('en-US')}` : String(p.total))

const More = ({ to }: { to: string }) => (
  <Link to={to} className="text-brand hover:underline">
    Show in the list
  </Link>
)

function Verdict({ down, trouble, hosts }: { down: number; trouble: number; hosts: number }) {
  const [icon, tone, text] =
    hosts === 0
      ? ['○', 'text-muted', 'Nothing is being watched yet.']
      : down > 0
        ? ['▼', 'text-crit', `${count(down, 'host is', 'hosts are')} not up${trouble ? `, and ${count(trouble, 'service is', 'services are')} in trouble` : ''}.`]
        : trouble > 0
          ? ['▲', 'text-warn', `All hosts are up. ${count(trouble, 'service is', 'services are')} in trouble.`]
          : ['✓', 'text-ok', 'No host is down and no service is in trouble.']
  return (
    <p className="flex items-center gap-3 rounded-xl border border-line bg-surface px-5 py-4 text-lg font-semibold">
      <span aria-hidden className={cx('text-xl', tone)}>
        {icon}
      </span>
      {text}
    </p>
  )
}

function Rows({ label, children }: { label: string; children: ReactNode }) {
  return (
    <ul aria-label={label} className="divide-y divide-line/60 text-sm">
      {children}
    </ul>
  )
}

function Row({ badge, since, output, children }: { badge: ReactNode; since: string | null; output: string; children: ReactNode }) {
  return (
    <li className="flex flex-wrap items-baseline gap-x-4 gap-y-1 py-2.5">
      <span className="w-24 shrink-0">{badge}</span>
      <span className="min-w-0 basis-56">{children}</span>
      {/* From the device: always plain text. */}
      <span className="line-clamp-2 min-w-0 flex-1 basis-64 break-words text-muted">{output || '—'}</span>
      <span className="text-muted">{since && <Time at={since} style="relative" />}</span>
    </li>
  )
}
