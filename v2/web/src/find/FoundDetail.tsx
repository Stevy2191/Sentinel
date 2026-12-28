import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { can, useMe } from '../auth/session'
import { PortState } from '../devices/PortState'
import { poeOf } from '../devices/optic'
import { errorsOf, portPath, portState, usePorts, type Port } from '../devices/ports'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { jackText, type WallJack } from '../jacks/jacks'
import { bits, formatValue } from '../status/graph'
import { Time } from '../time/Time'
import { Card, Table, buttonClass, type Column } from '../ui'
import { Chip } from '../ui/Chip'
import { addLink, makerOf, titleOf, useDetails, wayTo, type Been, type Details, type Found, type Place, type WayStep } from './find'

const LINK = 'font-medium text-brand hover:underline'

/** A switch and its port, as far as they may be seen. */
export function Where({ place, jack = place.jack }: { place: Pick<Place, 'on' | 'port' | 'how' | 'via' | 'jack'>; jack?: WallJack | null }) {
  const { on, port } = place
  const more = wayTo(place)
  return (
    <>
      {on ? (
        <Link to={`/hosts/${on.id}`} className={LINK}>
          {on.name}
        </Link>
      ) : (
        'A device you cannot see'
      )}
      {on && port && (
        <>
          {' '}
          <Link to={portPath(on.id, port.id)} className={LINK}>
            {port.name}
          </Link>
        </>
      )}
      {more && <span className="block break-words text-xs text-muted">{more}</span>}
      {jack && <span className="block break-words text-xs text-muted">{jackText(jack)}</span>}
    </>
  )
}

const HISTORY: Column<Been>[] = [
  { key: 'from', header: 'From', render: (b) => <Time at={b.from} /> },
  { key: 'to', header: 'To', render: (b) => (b.to === null ? 'Now' : <Time at={b.to} />) },
  { key: 'where', header: 'Where', render: (b) => <Where place={b} /> },
  { key: 'vlan', header: 'VLAN', render: (b) => b.vlans.join(', ') || '—' },
  { key: 'address', header: 'Address', render: (b) => b.addresses.join(', ') || '—' },
]

/** One device: what it is, where it is plugged in, and where it was. */
export function FoundDetail({ found, back }: { found: Found; back: string }) {
  const details = useDetails(found.mac)
  if (found.mac === null) return <Facts details={{ device: found, been: [], way: [] }} back={back} />
  if (details.data)
    return (
      <>
        <Facts details={details.data} back={back} />
        {details.data.been.length > 0 && (
          <section aria-label="Where it has been" className="flex min-h-60 flex-1 flex-col gap-2">
            <h2 className="font-semibold">
              Where it has been <span className="ml-1 text-sm font-normal text-muted">Last 30 days</span>
            </h2>
            <div className="min-h-0 flex-1">
              <Table label="Where it has been" columns={HISTORY} rows={details.data.been} rowKey={(b) => `${b.port?.id} ${b.from}`} />
            </div>
          </section>
        )}
      </>
    )
  if (details.isError) return <ErrorState error={details.error} what="the device" onRetry={() => void details.refetch()} />
  return <Loading />
}

function Facts({ details: { device, way }, back }: { details: Details; back: string }) {
  const add = addLink(device, back)
  const mayAdd = can(useMe(), 'inventory.edit')
  const { place, mac } = device
  const switchPort = place && place.how !== 'arp' ? place : null
  const ports = usePorts(switchPort?.on?.id ?? 0, !!switchPort?.on && !!switchPort.port)
  const port = ports.data?.find((p) => p.id === switchPort?.port?.id)
  const names = [...new Set(device.addresses.flatMap((a) => [a.dns, a.netbios]).filter((n) => n !== null))]
  return (
    <Card
      title={titleOf(device)}
      actions={
        device.host ? (
          <Link to={`/hosts/${device.host.id}`} className={buttonClass('secondary', 'sm')}>
            Open host
          </Link>
        ) : (
          add &&
          mayAdd && (
            <Link to={add} className={buttonClass('secondary', 'sm')}>
              Add host
            </Link>
          )
        )
      }
    >
      <div className="grid gap-x-8 gap-y-6 md:grid-cols-2 xl:grid-cols-[1.1fr_1fr_0.8fr]">
        <Rows
          rows={[
            ['MAC address', mac && <span className="font-mono text-[13px]">{mac}</span>],
            ['Address', device.addresses.map((a) => a.address).join(', ')],
            ['Name', names.join(', ')],
            ['Calls itself', device.says],
            ['Maker', makerOf(device)],
            ['Serial number', device.serial],
            ['Last seen', place && <Time at={place.seen} style="relative" />],
          ]}
        />
        {place ? (
          <Rows
            rows={[
              [place.how === 'arp' ? 'Address known by' : 'Plugged into', <Where key="w" place={place} jack={null} />],
              ['Wall jack', place.jack && jackText(place.jack)],
              ['There since', <Time key="t" at={place.since} />],
              ['VLAN', place.vlan],
              ...(port ? portRows(port) : []),
            ]}
          />
        ) : (
          <p className="text-sm text-muted">No switch or router has seen it in the last 30 days.</p>
        )}
        {way.length > 1 && <Way way={way} />}
      </div>
    </Card>
  )
}

type Row = [string, ReactNode]

function Rows({ rows }: { rows: Row[] }) {
  return (
    <dl className="grid grid-cols-[auto_1fr] content-start gap-x-6 gap-y-1.5 text-sm">
      {rows
        .filter(([, v]) => v)
        .map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-muted">{k}</dt>
            <dd className="min-w-0 break-words">{v}</dd>
          </div>
        ))}
    </dl>
  )
}

function portRows(p: Port): Row[] {
  const up = portState(p) === 'up'
  const { 'port.in': coming, 'port.out': going } = p.values
  const errors = errorsOf(p)
  return [
    [
      'Link',
      <span key="l" className="flex flex-wrap items-center gap-2">
        <PortState state={portState(p)} />
        {up && [p.speed_bps && bits(p.speed_bps), p.duplex && `${p.duplex} duplex`].filter(Boolean).join(', ')}
      </span>,
    ],
    // As the device on the port sees it would be the other way around.
    ['Traffic now', up && coming !== undefined && going !== undefined && `${bits(coming)} in, ${bits(going)} out`],
    ['Errors', up && errors !== null && (errors === 0 ? 'None' : <span className="text-warn">▲ {errors < 0.1 ? '<0.1' : formatValue(errors, '')} a second</span>)],
    ['Power over Ethernet', poeOf(p)],
  ]
}

/** From the farthest device that has it in its tables down to its port. */
function Way({ way }: { way: WayStep[] }) {
  return (
    <div className="text-sm">
      <h3 className="mb-1.5 text-muted">The way to it</h3>
      <ol>
        {way.map((s, i) => (
          <li key={i}>
            {s.host ? (
              <Link to={`/hosts/${s.host.id}`} className={LINK}>
                {s.host.name}
              </Link>
            ) : (
              'A device you cannot see'
            )}{' '}
            {s.port && s.host && (
              <Link to={portPath(s.host.id, s.port.id)} className="text-brand hover:underline">
                {s.port.name}
              </Link>
            )}
            {i < way.length - 1 && (
              <span className="flex flex-wrap items-center gap-x-2 py-1 text-xs text-muted">
                <span aria-hidden>↓</span>
                {[s.speed_bps && bits(s.speed_bps), s.used !== null && `${formatValue(s.used, '%')} used`].filter(Boolean).join(', ')}
                {s.worked_out && <Chip kind="plain">? Worked out</Chip>}
              </span>
            )}
          </li>
        ))}
      </ol>
    </div>
  )
}
