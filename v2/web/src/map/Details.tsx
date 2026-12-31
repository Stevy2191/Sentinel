import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { useHost, useHostServices, useProblems } from '../host/host'
import { QuickActions } from '../host/QuickActions'
import { bits, formatValue } from '../status/graph'
import { TONES } from '../status/states'
import { Time } from '../time/Time'
import { Button, Card, buttonClass, cx } from '../ui'
import { around, count, deviceLook, isDown, isReached, lineOf, nameOf, neighborOf, nodeOf, odd, saidBy, type Chosen, type MapDevice, type MapEnd, type MapLink, type NetworkMap } from './map'

/** It lies on the map, which stays where it is. */
const PANEL = 'max-h-full overflow-y-auto shadow-2xl'

const KINDS: Record<MapDevice['kind'], string> = { firewall: 'Firewall', router: 'Router', switch: 'Switch', access_point: 'Access point', server: 'Server', hypervisor: 'Hypervisor' }

function State({ device }: { device: MapDevice }) {
  const look = deviceLook(device)
  return (
    <span title={look.name} className={cx('inline-flex items-center gap-1.5 whitespace-nowrap rounded px-2 py-0.5 text-[13px] font-medium', TONES[look.tone])}>
      <span aria-hidden>{look.icon}</span>
      {look.word}
    </span>
  )
}

/** What was clicked. */
export function Details({ map, chosen, onChoose }: { map: NetworkMap; chosen: Chosen; onChoose: (chosen: Chosen) => void }) {
  const close = (
    <Button size="sm" aria-label="Close" title="Close" onClick={() => onChoose(null)}>
      ✕
    </Button>
  )
  if (chosen && 'device' in chosen) {
    const device = map.devices.find((d) => d.id === chosen.device)
    if (device) return <DeviceCard key={device.id} map={map} device={device} close={close} onChoose={onChoose} />
  }
  if (chosen && 'link' in chosen) {
    const line = lineOf(map.drawing, chosen.link)
    const links = map.links.filter((l) => line?.links.includes(l.id))
    if (links.length > 0) return <LinkCard map={map} links={links} close={close} />
  }
  return null
}

/** Devices with their state; a click chooses one. */
export function DeviceList({ label, devices, onChoose }: { label: string; devices: MapDevice[]; onChoose: (chosen: Chosen) => void }) {
  return (
    <ul aria-label={label} className="max-h-56 divide-y divide-line/60 overflow-y-auto">
      {devices.map((d) => (
        <li key={d.id} className="flex items-center gap-3 py-1.5 pr-2 text-sm">
          <State device={d} />
          <button type="button" className="min-w-0 truncate font-medium hover:underline" onClick={() => onChoose({ device: d.id })}>
            {nameOf(d)}
          </button>
          {d.since !== null && isDown(d) && (
            <span className="ml-auto text-muted">
              <Time at={d.since} style="relative" />
            </span>
          )}
        </li>
      ))}
    </ul>
  )
}

function Row({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted">{name}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </>
  )
}

function DeviceCard({ map, device, close, onChoose }: { map: NetworkMap; device: MapDevice; close: ReactNode; onChoose: (chosen: Chosen) => void }) {
  const host = useHost(device.id).data
  const services = useHostServices(device.id).data?.items
  const problems = useProblems(device.id).data?.filter((p) => !p.closed_at) ?? []
  const { up: above, beside, ...below } = around(map, device.id)
  const up = above.filter((l) => !isReached(l))
  const through = map.links.filter((l) => isReached(l) && l.a.host_id === device.id)
  const site = map.sites.find((s) => s.id === device.site_id)
  const mates = (nodeOf(map.drawing, device.id)?.devices ?? []).flatMap((id) => map.devices.find((d) => d.id === id) ?? [])
  const behind = [
    below.switches > 0 && count(below.switches, 'network device'),
    below.access_points > 0 && count(below.access_points, 'AP'),
    below.servers > 0 && count(below.servers, 'server'),
    below.hypervisors > 0 && count(below.hypervisors, 'hypervisor'),
    below.stations > 0 && count(below.stations, 'end device'),
  ].filter(Boolean)
  return (
    <Card
      className={PANEL}
      title={device.name}
      detail={<State device={device} />}
      actions={
        <>
          <Link to={`/hosts/${device.id}`} className={buttonClass('secondary', 'sm')}>
            Host page
          </Link>
          {close}
        </>
      }
    >
      <div className="grid gap-4">
        <dl className="grid grid-cols-[5.5rem_minmax(0,1fr)] gap-x-3 gap-y-1.5 text-sm">
          {device.label && <Row name="Here">{device.label}</Row>}
          {site && <Row name="Site">{site.name}</Row>}
          {device.runs_at && (
            <Row name="Running at">
              <span className="text-warn">{device.runs_at}</span>
            </Row>
          )}
          {device.vlan !== null && <Row name="VLAN">{device.vlan}</Row>}
          <Row name="Kind">{KINDS[device.kind]}</Row>
          {device.address && <Row name="Address">{device.address}</Row>}
          {up.length > 0 && (
            <Row name={up.length === 1 ? 'Uplink' : 'Uplinks'}>
              <Cables map={map} device={device.id} links={up} />
            </Row>
          )}
          {through.length > 0 && (
            <Row name="Reached through">
              {through.map((l) => (
                <div key={l.id}>
                  <EndName map={map} link={l} end={l.b} />, link not seen
                </div>
              ))}
            </Row>
          )}
          {beside.some((l) => !isReached(l)) && (
            <Row name="Beside it">
              <Cables map={map} device={device.id} links={beside.filter((l) => !isReached(l))} />
            </Row>
          )}
          {behind.length > 0 && <Row name="Behind it">{behind.join(', ')}</Row>}
          {problems.length > 0 && (
            <Row name={problems.length === 1 ? 'Problem' : 'Problems'}>
              {problems.slice(0, 3).map((p) => (
                <div key={p.id} className="truncate">
                  <Link to={`/problems/${p.id}`} className="text-brand hover:underline">
                    {[p.service || 'Host check', p.trigger].filter(Boolean).join(': ')}
                  </Link>
                </div>
              ))}
              {problems.length > 3 && (
                <Link to={`/hosts/${device.id}`} className="text-brand hover:underline">
                  {problems.length - 3} more
                </Link>
              )}
            </Row>
          )}
        </dl>
        {mates.length > 1 && <DeviceList label="Folded together" devices={mates} onChoose={onChoose} />}
        {host && <QuickActions host={host} services={services} onMap />}
      </div>
    </Card>
  )
}

/** Each from its own port to the other end. */
function Cables({ map, device, links }: { map: NetworkMap; device: number; links: MapLink[] }) {
  return links.map((l) => {
    const [own, other] = l.a.host_id === device ? [l.a, l.b] : [l.b, l.a]
    return (
      <div key={l.id}>
        <EndName map={map} link={l} end={own} portOnly /> to <EndName map={map} link={l} end={other} />
      </div>
    )
  })
}

/** "core-sw-01 0/25", each a link to its page. */
function EndName({ map, link, end, portOnly }: { map: NetworkMap; link: MapLink; end: MapEnd; portOnly?: boolean }) {
  const device = map.devices.find((d) => d.id === end.host_id)
  if (!device) return <span>{link.basis === 'port' ? 'Internet' : (neighborOf(map, end) ?? 'another site')}</span>
  return (
    <>
      {!portOnly && (
        <Link to={`/hosts/${device.id}`} className="text-brand hover:underline">
          {nameOf(device)}
        </Link>
      )}
      {!portOnly && end.port && ' '}
      {end.port ? (
        end.port_id !== null ? (
          <Link to={`/hosts/${device.id}/ports/${end.port_id}`} title={end.description ?? undefined} className="text-brand hover:underline">
            {end.port}
          </Link>
        ) : (
          end.port
        )
      ) : (
        portOnly && 'Port not known'
      )}
    </>
  )
}

const REDUNDANCY = { pair: 'Keeps the pair in step', standby: 'Backup, waiting', in_use: 'Backup, in use now' }
const STATES = { up: 'Up', down: 'Down', unknown: 'Not known' }

function LinkCard({ map, links, close }: { map: NetworkMap; links: MapLink[]; close: ReactNode }) {
  const name = (e: MapEnd | undefined, l: MapLink | undefined) => map.devices.find((d) => d.id === e?.host_id)?.name ?? (l?.basis === 'port' ? 'Internet' : (neighborOf(map, e) ?? 'Another site'))
  const [first] = links
  const cables = links.filter((l) => !l.line && !isReached(l)).length
  return (
    <Card className={PANEL} title={`${name(first?.a, first)} to ${name(first?.b, first)}`} detail={cables > 1 ? count(cables, 'cable') : undefined} actions={close}>
      <div className="grid gap-4">
        {links.map((l) => (
          <dl key={l.id} className="grid grid-cols-[5.5rem_minmax(0,1fr)] gap-x-3 gap-y-1.5 border-t border-line/60 pt-3 text-sm first:border-0 first:pt-0">
            <Row name={l.line || isReached(l) ? 'Line' : 'Ports'}>
              <EndName map={map} link={l} end={l.a} /> {isReached(l) ? 'is reached through' : 'to'} <EndName map={map} link={l} end={l.b} />
            </Row>
            {isReached(l) && <Row name="Link">Not seen by Sentinel</Row>}
            {!isReached(l) && (!l.line || l.service) && (
              <Row name="State">
                <span className={cx(l.state === 'down' && 'font-semibold text-crit')}>{STATES[l.state]}</span>
                {l.speed_bps !== null && `, ${bits(l.speed_bps)}`}
                {odd(l) && <span className="block">{odd(l)}</span>}
              </Row>
            )}
            {l.redundancy && <Row name="Redundancy">{REDUNDANCY[l.redundancy]}</Row>}
            {l.forward_bps !== null && l.back_bps !== null && (
              <Row name="Traffic">
                {bits(l.forward_bps)} to {name(l.b, l)}, {bits(l.back_bps)} back
                {l.used !== null && ` (${formatValue(l.used, '%')} used)`}
              </Row>
            )}
            {l.errors !== null && <Row name="Errors">{l.errors === 0 ? 'None' : `${l.errors < 0.1 ? 'Under 0.1' : l.errors.toFixed(1)} per second`}</Row>}
            <Row name="Found by">
              {saidBy(l)}
              {l.line && ', not a cable'}
              {l.faded && l.last_seen !== null && (
                <>
                  , last seen <Time at={l.last_seen} style="relative" />
                </>
              )}
            </Row>
          </dl>
        ))}
      </div>
    </Card>
  )
}
