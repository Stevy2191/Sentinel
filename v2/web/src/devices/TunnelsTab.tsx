import { Link } from 'react-router'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { bits } from '../status/graph'
import { Time } from '../time/Time'
import { Button, Table, cx, type Column } from '../ui'
import { area, isWatched, useAlerts, useTunnels, type VpnTunnel } from './tunnels'

const [W, H] = [240, 32]

/** The site-to-site VPN tunnels of a firewall. */
export function TunnelsTab({ host }: { host: number }) {
  const all = useTunnels(host)
  const mayEdit = can(useMe(), 'inventory.edit')
  const alerts = useAlerts(host)
  if (!all.data && all.isError) return <ErrorState error={all.error} what="the VPN tunnels" onRetry={() => void all.refetch()} />
  const rows = all.data ?? []
  if (all.data && rows.length === 0) return <EmptyState title="No VPN tunnels">This device has no site-to-site tunnels.</EmptyState>
  const off = rows.filter((t) => !isWatched(t))
  const columns: Column<VpnTunnel>[] = [
    { key: 'state', header: 'State', sortValue: (t) => (isWatched(t) ? 0 : 1) * 3 + ['down', 'partly', 'up'].indexOf(t.state), render: (t) => <State tunnel={t} /> },
    {
      key: 'name',
      header: 'Tunnel',
      sortValue: (t) => t.name.toLowerCase(),
      render: (t) =>
        t.service_id !== null ? (
          <Link to={`/services/${t.service_id}`} className="font-medium text-brand hover:underline">
            {t.name}
          </Link>
        ) : (
          <span className="font-medium">{t.name}</span>
        ),
    },
    {
      key: 'gateway',
      header: 'Other end',
      render: (t) => (
        <>
          {t.peer && (
            <Link to={`/hosts/${t.peer.id}`} className="block text-brand hover:underline">
              {t.peer.name}
            </Link>
          )}
          <span className={cx('font-mono text-[13px]', t.peer && 'text-muted')}>{t.gateway ?? '—'}</span>
        </>
      ),
    },
    {
      key: 'networks',
      header: 'Networks behind it',
      render: (t) => (t.networks.length === 0 ? '—' : t.networks.map((n) => <span key={n} className="block whitespace-nowrap font-mono text-[13px]">{n === '0.0.0.0/0' ? 'Any' : n}</span>)),
    },
    { key: 'traffic', header: 'Traffic, 24 hours', render: (t) => <Traffic tunnel={t} /> },
    { key: 'in', header: 'In', align: 'right', sortValue: (t) => t.bps_in ?? -1, render: (t) => <Rate of={t.bps_in} /> },
    { key: 'out', header: 'Out', align: 'right', sortValue: (t) => t.bps_out ?? -1, render: (t) => <Rate of={t.bps_out} /> },
    { key: 'since', header: 'Since', sortValue: (t) => t.since ?? 0, render: (t) => (t.since && isWatched(t) ? <Time at={t.since} style="relative" /> : <span className="text-muted">—</span>) },
    {
      key: 'alerts',
      header: 'Alerts',
      render: (t) => {
        const on = isWatched(t)
        const word = on ? 'On' : t.service_state === 'paused' ? 'Paused' : 'Off'
        if (!mayEdit) return <span className={cx(!on && 'text-muted')}>{word}</span>
        return (
          <Button size="sm" variant={on ? 'secondary' : 'ghost'} aria-pressed={on} aria-label={`Alerts for ${t.name}`} title={on ? 'Turn off' : 'Turn on'} disabled={alerts.isPending} onClick={() => alerts.mutate({ tunnels: [t], on: !on })}>
            {word}
          </Button>
        )
      },
    },
  ]
  return (
    <div className="flex flex-col gap-3">
      {mayEdit && off.length > 1 && off.length === rows.length && (
        <div className="flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface px-5 py-3 text-sm">
          <span>Nobody is told yet when one of these goes down.</span>
          <Button size="sm" className="ml-auto" busy={alerts.isPending} onClick={() => alerts.mutate({ tunnels: off, on: true })}>
            Alerts on for all {off.length}
          </Button>
        </div>
      )}
      {alerts.isError && <FormError error={alerts.error} />}
      <div className="lg:h-[max(24rem,calc(100dvh-19rem))]">
        <Table label="VPN tunnels" columns={columns} rows={rows} rowKey={(t) => t.name} loading={all.isPending} />
      </div>
    </div>
  )
}

const LOOKS = { up: ['✓', 'Up', 'bg-ok/15 text-ok'], partly: ['▲', 'Partly up', 'bg-warn/15 text-warn'], down: ['✕', 'Down', 'bg-crit/15 text-crit'] } as const

function State({ tunnel }: { tunnel: VpnTunnel }) {
  const [icon, word, tone] = LOOKS[tunnel.state]
  // Down without alerts is how a backup is supposed to be, as far as we know.
  const calm = tunnel.state === 'down' && !isWatched(tunnel)
  return (
    <>
      <span className={cx('inline-flex items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold', calm ? 'bg-raised text-muted' : tone)}>
        {!calm && <span aria-hidden>{icon}</span>}
        {word}
      </span>
      {tunnel.state === 'partly' && <span className="mt-1 block text-xs text-muted">{tunnel.says}</span>}
    </>
  )
}

const Rate = ({ of }: { of: number | null }) => <span className="whitespace-nowrap tabular-nums">{of ? bits(of) : <span className="text-muted">—</span>}</span>

function Traffic({ tunnel }: { tunnel: VpnTunnel }) {
  const drawn = area(tunnel.traffic, W, H)
  if (!drawn) return <span className="text-muted">Nothing</span>
  const most = tunnel.traffic.reduce((m, p) => Math.max(m, p[1]), 0)
  return (
    <svg role="img" aria-label={`${tunnel.name}: up to ${bits(most)}`} viewBox={`0 -1 ${W} ${H + 2}`} preserveAspectRatio="none" className="block h-9 w-60 max-w-full text-brand">
      <title>{`Up to ${bits(most)}, in and out together`}</title>
      <path d={drawn.fill} fill="currentColor" fillOpacity={0.2} />
      <path d={drawn.line} fill="none" stroke="currentColor" strokeWidth={1.5} vectorEffect="non-scaling-stroke" />
    </svg>
  )
}
