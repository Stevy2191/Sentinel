import type { ReactNode } from 'react'
import { Link } from 'react-router'
import type { Server } from '../agents/server'
import { AgentCard } from '../agents/AgentCard'
import { can, useMe } from '../auth/session'
import { BusiestPorts } from '../devices/BusiestPorts'
import { DeviceTiles } from '../devices/DeviceTiles'
import { SuppliesCard } from '../devices/SuppliesCard'
import { modelText, versionText } from '../devices/devices'
import type { KnownDevice } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { HostFieldsCard } from '../fields/HostFieldsCard'
import { settingName } from '../inventory/settings'
import { SiftBar } from '../list/SiftBar'
import type { Facet } from '../list/sift'
import { useSifted } from '../list/use-sifted'
import { FrontPanel } from '../panel/FrontPanel'
import { SERVICE_STATES } from '../status/states'
import type { ServiceStatus } from '../status/types'
import { Time } from '../time/Time'
import { Button, Card, buttonClass, cx } from '../ui'
import { DayGraphs } from './DayGraphs'
import { changeLines, hostCheckText, reachBy, type ConfigChange, type Host } from './host'
import { hostKind, isDevice } from './host-kinds'
import { PastBox } from './PastBox'
import { ProblemTable } from './Problems'
import { RelativesCard } from './RelativesCard'
import { ServiceTable } from './ServiceTable'
import { SettingsCard } from './SettingsCard'
import { RecentEvents, StateChanges } from './StateChanges'
import { TagsCard } from './TagsCard'
import { RunsOnCard } from '../virt/RunsOnCard'
import { WhereCard } from './WhereCard'

/** Up to so many services leave room for larger graphs. */
const ROOMY = 5

interface OverviewTabProps {
  host: Host
  services: ServiceStatus[] | undefined
  /** What it says of itself, when it is read over SNMP. */
  device: KnownDevice | null | undefined
  onTab: (tab: string) => void
  onAdd?: () => void
  /** Reads it over SNMP, or more of it. */
  onSnmp?: () => void
}

export function OverviewTab({ host, services, device, onTab, onAdd, onSnmp }: OverviewTabProps) {
  const ports = !!device && host.kind === 'network'
  return (
    <div className="grid gap-4">
      {device && <DeviceTiles host={host.id} kind={host.kind} device={device} />}
      {device && host.kind === 'network' && <FrontPanel host={host} device={device} />}
      <div className="grid gap-4 xl:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        {/* As tall as the cards beside it: the graphs take what is left. */}
        <div className="flex min-w-0 flex-col gap-4">
          {device && host.kind === 'printer' && <SuppliesCard host={host.id} />}
          <DayGraphs host={host.id} kind={host.kind} roomy={services !== undefined && services.length <= ROOMY} onAll={() => onTab('graphs')} />
          <Card
            tight
            title="What’s monitored"
            detail={services && `${services.length} ${services.length === 1 ? 'service' : 'services'}`}
            actions={
              <>
                {onSnmp && (
                  <button type="button" className="text-brand hover:underline" onClick={onSnmp}>
                    {services?.some((s) => s.kind === 'snmp') ? 'Watch more' : 'Read over SNMP'}
                  </button>
                )}
                {onAdd && (
                  <button type="button" className="text-brand hover:underline" onClick={onAdd}>
                    Add service
                  </button>
                )}
              </>
            }
          >
            {!services ? (
              <div className="h-24 animate-pulse rounded bg-raised" />
            ) : services.length === 0 ? (
              <p className="text-sm text-muted">Nothing but the host check so far.</p>
            ) : (
              <div className="-mr-2 md:max-h-[27rem] overflow-y-auto pr-2">
                <ServiceTable services={services} lines />
              </div>
            )}
          </Card>
        </div>
        <div className="grid min-w-0 content-start gap-4 md:grid-cols-2 xl:grid-cols-1">
          <AboutCard host={host} device={device} short />
          <RunsOnCard host={host.id} />
          <WhereCard host={host.id} />
          <TagsCard host={host.id} />
          {!['none', 'self'].includes(host.check_mode) && <RelativesCard host={host} />}
          <HostFieldsCard host={host.id} />
        </div>
      </div>
      <div className={cx('grid gap-4', ports && 'xl:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]')}>
        <Card
          tight
          title="Recent events"
          actions={
            <button type="button" className="text-brand hover:underline" onClick={() => onTab('history')}>
              All history
            </button>
          }
        >
          <RecentEvents host={host.id} />
        </Card>
        {ports && <BusiestPorts host={host.id} onAll={() => onTab('interfaces')} />}
      </div>
    </div>
  )
}

/** `short` leaves out what the top of the page says. */
function AboutCard({ host, device, server, short, onEdit }: { host: Host; device?: KnownDevice | null; server?: boolean; short?: boolean; onEdit?: () => void }) {
  const rows: Array<[string, string | null]> = [
    ['Type', server && host.kind === 'device' ? 'Server' : hostKind(host.kind).title],
    ['Model', device && !short ? modelText(device.facts) || null : null],
    ['Version', device && !short ? versionText(device.facts) || null : null],
    ['Serial number', device?.facts.serial ?? null],
    ['Location', device?.facts.location ?? null],
    ['Address', short && reachBy(host) === host.address ? null : host.address],
    ['DNS name', short && reachBy(host) === host.dns_name ? null : host.dns_name],
    ['More addresses', host.addresses.join(', ') || null],
    ['Folder', short ? null : host.folder_path.join(' / ') || 'All hosts'],
    // Only news for a device.
    ['Host check', !isDevice(host.kind) && host.check_mode === 'none' ? null : hostCheckText(host)],
  ]
  return (
    <Card
      tight={short}
      title="About"
      actions={
        onEdit && (
          <Button size="sm" onClick={onEdit}>
            Change
          </Button>
        )
      }
    >
      <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
        {rows
          .filter(([, v]) => v)
          .map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-muted">{k}</dt>
              <dd className="break-words">{v}</dd>
            </div>
          ))}
      </dl>
      {host.links.length > 0 && (
        <ul className="mt-3 flex flex-wrap gap-x-4 gap-y-1 text-sm" aria-label="Links">
          {host.links.map((l) => (
            <li key={l.url + l.title}>
              <a href={l.url} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
                {l.title || l.url} <span aria-hidden>↗</span>
              </a>
            </li>
          ))}
        </ul>
      )}
      {/* Markdown the server turned into safe HTML. */}
      {host.notes_html && <div className="help-text mt-4 border-t border-line pt-3 text-sm" dangerouslySetInnerHTML={{ __html: host.notes_html }} />}
    </Card>
  )
}

const WORST = ['critical', 'warning', 'unknown', 'pending', 'ok', 'paused', 'disabled']
const SERVICE_FACETS: Facet<ServiceStatus>[] = [
  { key: 'state', label: 'State', of: (s) => ({ key: s.state, name: SERVICE_STATES[s.state].word, order: WORST.indexOf(s.state) }) },
  { key: 'planned', label: 'Downtime', of: (s) => (s.in_downtime ? { key: 'yes', name: 'Planned' } : { key: 'no', name: 'None' }) },
]
const SERVICE_SEARCH = (s: ServiceStatus) => [s.name, s.output]
const SERVICE_VALUES = [
  { key: 'state', header: 'State', value: (s: ServiceStatus) => WORST.indexOf(s.state) },
  { key: 'name', header: 'Service', value: (s: ServiceStatus) => s.name },
  { key: 'now', header: 'Now', value: (s: ServiceStatus) => s.output || null },
  { key: 'since', header: 'Since', value: (s: ServiceStatus) => s.since },
  { key: 'checked', header: 'Checked', value: (s: ServiceStatus) => s.last_check },
]

function SiftedServices({ services }: { services: ServiceStatus[] }) {
  const list = useSifted({ rows: services, columns: SERVICE_VALUES, facets: SERVICE_FACETS, search: SERVICE_SEARCH })
  return (
    <div className="space-y-3">
      {services.length > 1 && <SiftBar label="Filter the services" placeholder="Service or result" bar={{ ...list.bar, facets: list.bar.facets.map((f) => ({ ...f, groups: false })) }} columns={SERVICE_VALUES} />}
      {list.matching.length === 0 ? <EmptyState title="Nothing matches" action={<Button onClick={list.clear}>Clear the filters</Button>} /> : <ServiceTable services={list.matching} times order={list.table} />}
    </div>
  )
}

interface ServicesTabProps {
  services: ServiceStatus[] | undefined
  error: unknown
  onRetry: () => void
  onAdd?: () => void
  /** Where checks of a server are added. */
  addAt?: string
  /** To what else is known, beside Add service. */
  links?: ReactNode
}

export function ServicesTab({ services, error, onRetry, onAdd, addAt, links }: ServicesTabProps) {
  if (!services && error) return <ErrorState error={error} what="the services" onRetry={onRetry} />
  if (!services) return <div className="h-40 animate-pulse rounded-xl bg-raised" />
  const add = addAt ? (
    <Link to={addAt} className={buttonClass('primary')}>
      Add a check
    </Link>
  ) : onAdd && (
    <Button variant="primary" onClick={onAdd}>
      Add service
    </Button>
  )
  if (services.length === 0)
    return (
      <EmptyState title="No services yet" action={add}>
        A service is one thing checked on this host, such as a port or a website.
      </EmptyState>
    )
  return (
    <Card
      title={links ? 'What Sentinel checks' : 'Services'}
      detail="the worst first"
      actions={
        <>
          {links}
          {add}
        </>
      }
    >
      <SiftedServices services={services} />
    </Card>
  )
}

export function HistoryTab({ host }: { host: number }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  return (
    <div className="grid gap-5">
      <Card title="Problems" detail="open ones first">
        <ProblemTable host={host} />
      </Card>
      <Card title="State changes">
        <StateChanges host={host} />
      </Card>
      {mayEdit && <ChangesCard host={host} />}
    </div>
  )
}

const DID = { create: 'added', update: 'changed', delete: 'deleted' }

function ChangesCard({ host }: { host: number }) {
  const what = (c: ConfigChange) => (c.object_type === 'host' ? 'the host' : c.object_type === 'service' ? `service ${c.name}` : `setting ${settingName(c.name)}`)
  return (
    <Card title="Changes" detail="who changed what">
      <PastBox<ConfigChange> host={host} what="changes" name="changes" empty="Nobody has changed anything yet.">
        {(rows) => (
          <ul className="divide-y divide-line/60 text-sm" aria-label="Changes">
            {rows.map((c) => (
              <li key={c.id} className="flex flex-wrap gap-x-4 gap-y-0.5 py-2">
                <span className="text-muted">
                  <Time at={c.at} />
                </span>
                <span className="min-w-0 flex-1 basis-64">
                  <strong className="font-semibold">{c.actor}</strong> {DID[c.action]} {what(c)}
                  {changeLines(c).map((l) => (
                    <span key={l} className="block break-words text-muted">
                      {l}
                    </span>
                  ))}
                </span>
              </li>
            ))}
          </ul>
        )}
      </PastBox>
    </Card>
  )
}

interface SettingsTabProps {
  host: Host
  /** Its agent, when it has one. Its page says here what others say on their
   * Overview. */
  server: Server | null | undefined
  device?: KnownDevice | null
  onEdit: () => void
}

export function SettingsTab({ host, server, device, onEdit }: SettingsTabProps) {
  const mayEdit = can(useMe(), 'inventory.edit')
  return (
    <div className="grid gap-5">
      <div className="grid items-start gap-5 xl:grid-cols-2">
        <AboutCard host={host} device={server ? device : undefined} server={!!server} onEdit={mayEdit ? onEdit : undefined} />
        {server && <AgentCard host={host.id} server={server} />}
        <TagsCard host={host.id} />
        {server && !['none', 'self'].includes(host.check_mode) && <RelativesCard host={host} />}
        {server && <HostFieldsCard host={host.id} />}
      </div>
      <SettingsCard host={host.id} kind={host.kind} />
      <p className="text-sm text-muted">
        To set something for many hosts, use{' '}
        <Link to="/config/rules" className="text-brand hover:underline">
          Thresholds and settings
        </Link>
        .
      </p>
    </div>
  )
}
