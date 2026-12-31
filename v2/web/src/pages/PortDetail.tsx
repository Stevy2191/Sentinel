import { useState, type ReactNode } from 'react'
import { Link, useParams } from 'react-router'
import { useCrumb } from '../app/crumb'
import { usePageTitle } from '../app/page-title'
import { can, useMe } from '../auth/session'
import { MonthTable } from '../devices/MonthTable'
import { PortAlerts } from '../devices/PortAlerts'
import { PortErrors } from '../devices/PortErrors'
import { PortRole } from '../devices/PortRole'
import { PortState } from '../devices/PortState'
import { PortTraffic } from '../devices/PortTraffic'
import { useNeighbors } from '../devices/neighbors'
import { opticOf, poeOf } from '../devices/optic'
import { monthName, portPath, portState, usePortMonths, usePorts, type Port } from '../devices/ports'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { useHost, useProblems, type Host } from '../host/host'
import { OpenProblems } from '../host/Problems'
import { JackDialog } from '../jacks/JackDialog'
import { jackText, useJacks } from '../jacks/jacks'
import { LimitsCard } from '../service/LimitsCard'
import { useService } from '../service/service'
import { bits, formatValue } from '../status/graph'
import { Tile } from '../system/Tiles'
import { Time } from '../time/Time'
import { Card, buttonClass, cx } from '../ui'

const number = (s: string | undefined) => (s && /^\d+$/.test(s) ? Number(s) : 0)

export function PortDetail() {
  const { id, port } = useParams()
  const host = useHost(number(id))
  const ports = usePorts(number(id))
  const found = ports.data?.find((p) => p.id === number(port))
  const name = found && (found.name || found.long_name)
  useCrumb(name, host.data && { label: host.data.name, to: `/hosts/${host.data.id}?tab=interfaces` })
  usePageTitle(name && host.data ? `${name} on ${host.data.name}` : 'Port')
  if (host.data && found) return <Detail key={found.id} host={host.data} port={found} ports={ports.data ?? []} />
  const failed = host.isError ? host : ports.isError ? ports : null
  if (failed || (host.data && ports.data))
    return (
      <ErrorState error={failed?.error ?? new Error('This port is not there, or not any more.')} what="the port" onRetry={() => void (failed ?? ports).refetch()} full>
        <Link to={`/hosts/${number(id)}`} className={buttonClass()}>
          Its host
        </Link>
      </ErrorState>
    )
  return <Loading full />
}

const LINK = 'text-brand hover:underline'

function Detail({ host, port, ports }: { host: Host; port: Port; ports: Port[] }) {
  const near = useNeighbors(host.id).data?.neighbors.filter((n) => n.port?.id === port.id && !n.gone) ?? []
  const bundle = ports.find((p) => p.id === port.bundle)
  const jacks = useJacks(host.id)
  const jack = jacks.data?.find((j) => j.port.id === port.id)
  // Not on a VLAN interface or a bundle.
  const mayEdit = can(useMe(), 'inventory.edit') && port.kind === 'physical' && jacks.isSuccess
  const [patching, setPatching] = useState(false)
  const members = ports.filter((p) => p.bundle === port.id)
  // The bundle speaks for its ports.
  const check = useService(port.service_id ?? 0, port.service_id !== null).data
  const by = port.service_id ?? bundle?.service_id ?? null
  const problems = useProblems(host.id, by ?? 0).data
  const state = portState(port)
  const list = (all: Port[]) =>
    all.map((p, i) => (
      <span key={p.id}>
        {i > 0 && ', '}
        <Link to={portPath(host.id, p.id)} className={LINK}>
          {p.name}
        </Link>
      </span>
    ))
  const rows: Array<[string, ReactNode]> = [
    [
      'Connected to',
      near.length > 0 &&
        near.map((n) => (
          <span key={`${n.name} ${n.its_port}`} className="block">
            {n.host ? (
              <Link to={`/hosts/${n.host.id}`} className={LINK}>
                {n.host.name}
              </Link>
            ) : (
              n.name
            )}
            {n.its_port && ', '}
            {n.host && n.its_port_id ? (
              <Link to={portPath(n.host.id, n.its_port_id)} className={LINK}>
                {n.its_port}
              </Link>
            ) : (
              n.its_port
            )}
          </span>
        )),
    ],
    ['Long name', port.long_name !== port.name && port.long_name],
    ['Part of', bundle && list([bundle])],
    ['Ports in it', members.length > 0 && list(members)],
    [
      'Wall jack',
      (jack || mayEdit) && (
        <span className="inline-flex flex-wrap items-center gap-x-3">
          {jack && jackText(jack)}
          {mayEdit && (
            <button type="button" onClick={() => setPatching(true)} className={LINK}>
              {jack ? 'Edit' : 'Add'}
            </button>
          )}
        </span>
      ),
    ],
    ['VLAN', port.vlan],
    ['Tagged VLANs', port.tagged_vlans],
    ['Power over Ethernet', poeOf(port)],
    ['MAC address', port.mac],
    ['Down since', state === 'down' && port.down_since && <Time at={port.down_since} />],
  ]
  const optic = opticOf(port)
  const known = rows.filter(([, v]) => v)
  return (
    <div className="grid gap-4">
      {patching && <JackDialog port={port.id} at={`${host.name} ${port.name}`} jack={jack} onClose={() => setPatching(false)} />}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <PortState state={state} />
        <h1 className="break-all text-2xl font-semibold">{port.name || port.long_name}</h1>
        <p className="break-words text-sm text-muted">
          {port.description && `${port.description} · `}
          on{' '}
          <Link to={`/hosts/${host.id}?tab=interfaces`} className={LINK}>
            {host.name}
          </Link>
          {port.speed_bps ? ` · ${bits(port.speed_bps)}` : ''}
          {port.duplex && ` · ${port.duplex} duplex`}
        </p>
      </div>
      {by !== null && problems && <OpenProblems problems={problems} />}
      <Tiles host={host.id} port={port} />
      <PortTraffic host={host.id} port={port} />
      <div className="grid items-start gap-4 xl:grid-cols-2">
        <div className="grid min-w-0 gap-4">
          <PortErrors host={host.id} port={port} />
          <Card title="By month" detail="95th percentile and total">
            <MonthTable host={host.id} ports={[port.id]} />
          </Card>
        </div>
        <div className="grid min-w-0 gap-4">
          <Card title="Details">
            <div className="grid gap-5">
              {known.length > 0 && (
                <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
                  {known.map(([k, v]) => (
                    <div key={k} className="contents">
                      <dt className="text-muted">{k}</dt>
                      <dd className="min-w-0 break-words">{v}</dd>
                    </div>
                  ))}
                </dl>
              )}
              <div className="grid gap-5 sm:grid-cols-2">
                <PortRole host={host.id} port={port} />
                <PortAlerts host={host.id} port={port} bundle={bundle} />
              </div>
            </div>
          </Card>
          {optic.length > 0 && (
            <Card title="Optic">
              <dl className="grid grid-cols-[auto_auto_1fr] gap-x-6 gap-y-1.5 text-sm">
                {optic.map((o) => (
                  <div key={o.name} className="contents">
                    <dt className="text-muted">{o.name}</dt>
                    <dd className={cx('tabular-nums', o.beyond && 'font-medium text-warn')}>
                      {o.beyond && <span aria-hidden>▲ </span>}
                      {o.value}
                    </dd>
                    <dd className="text-muted">{o.range}</dd>
                  </div>
                ))}
              </dl>
            </Card>
          )}
          {check && <LimitsCard service={check} />}
        </div>
      </div>
    </div>
  )
}

/** What goes through it now, and this month. */
function Tiles({ host, port }: { host: number; port: Port }) {
  const month = usePortMonths(host, [port.id]).data?.months[0]
  const v = port.values
  const used = (n: number | undefined) => n !== undefined && `${formatValue(n, '%')} of its speed`
  const pair = (a: number | undefined, b: number | undefined) => (a === undefined && b === undefined ? undefined : (a ?? 0) + (b ?? 0))
  const small = (n: number) => (n > 0 && n < 0.1 ? '<0.1' : formatValue(n, ''))
  const errors = pair(v['port.in_errors'], v['port.out_errors'])
  const discards = pair(v['port.in_discards'], v['port.out_discards'])
  const [most, other] = (month?.in_p95 ?? 0) >= (month?.out_p95 ?? 0) ? (['in', 'out'] as const) : (['out', 'in'] as const)
  const p95 = month && { in: month.in_p95, out: month.out_p95 }
  return (
    <dl className="grid grid-cols-2 gap-3 empty:hidden xl:grid-cols-4">
      {v['port.in'] !== undefined && (
        <Tile small name="In now" value={bits(v['port.in'])}>
          {used(v['port.in_used'])}
        </Tile>
      )}
      {v['port.out'] !== undefined && (
        <Tile small name="Out now" value={bits(v['port.out'])}>
          {used(v['port.out_used'])}
        </Tile>
      )}
      {month && p95 && p95[most] !== null && (
        <Tile small name={`95th percentile, ${monthName(month.month).split(' ')[0]}`} value={bits(p95[most])}>
          {most}
          {p95[other] !== null && ` · ${other} ${bits(p95[other])}`}
        </Tile>
      )}
      {(errors !== undefined || discards !== undefined) && (
        <Tile small name="Errors / discards" value={`${errors === undefined ? '—' : small(errors)} / ${discards === undefined ? '—' : small(discards)}`}>
          per second
        </Tile>
      )}
    </dl>
  )
}
