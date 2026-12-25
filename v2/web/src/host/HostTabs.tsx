import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { BusiestPorts } from '../devices/BusiestPorts'
import { DeviceTiles } from '../devices/DeviceTiles'
import { modelText, versionText } from '../devices/devices'
import type { KnownDevice } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { HostFieldsCard } from '../fields/HostFieldsCard'
import { LIVE } from '../live/live'
import { settingName } from '../inventory/settings'
import { FrontPanel } from '../panel/FrontPanel'
import { MiniGraph } from '../status/MiniGraph'
import type { GraphData, ServiceStatus } from '../status/types'
import { Time } from '../time/Time'
import { Button, Card } from '../ui'
import { changeLines, hostCheckText, reachBy, type ConfigChange, type Host } from './host'
import { hostKind, isDevice } from './host-kinds'
import { PastBox } from './PastBox'
import { ProblemTable } from './Problems'
import { QuickActions } from './QuickActions'
import { RelativesCard } from './RelativesCard'
import { ServiceTable } from './ServiceTable'
import { SettingsCard } from './SettingsCard'
import { RecentEvents, StateChanges } from './StateChanges'
import { TagsCard } from './TagsCard'

/** Services shown on the Overview, the worst first. */
const FEW = 12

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
  return (
    <div className="grid gap-4">
      <QuickActions host={host} services={services} />
      {device && <DeviceTiles host={host.id} device={device} />}
      {device && host.kind === 'network' && <FrontPanel host={host} device={device} />}
      <div className="grid items-start gap-4 lg:grid-cols-2 xl:grid-cols-[5fr_4fr_3fr]">
        <div className="grid min-w-0 gap-4">
          <Card
            tight
            title="What’s monitored"
            detail={services && `${services.length} ${services.length === 1 ? 'service' : 'services'}`}
            actions={
              <>
                {services && services.length > FEW && (
                  <button type="button" className="text-brand hover:underline" onClick={() => onTab('services')}>
                    Show all
                  </button>
                )}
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
              <ServiceTable services={services.slice(0, FEW)} />
            )}
          </Card>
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
        </div>
        <div className="grid min-w-0 gap-4">
          {device && <BusiestPorts host={host.id} onAll={() => onTab('interfaces')} />}
          {host.check_mode !== 'none' && <HostGraph host={host.id} />}
        </div>
        <div className="grid min-w-0 gap-4 lg:col-span-2 lg:grid-cols-2 xl:col-span-1 xl:grid-cols-1">
          <AboutCard host={host} device={device} short />
          <TagsCard host={host.id} />
          {!['none', 'self'].includes(host.check_mode) && <RelativesCard host={host} />}
          <HostFieldsCard host={host.id} />
        </div>
      </div>
    </div>
  )
}

function HostGraph({ host }: { host: number }) {
  const path = `/status/hosts/${host}/graph`
  const graph = useQuery({ queryKey: ['graph', path], queryFn: ({ signal }) => api<GraphData>('GET', path, undefined, signal), staleTime: 60_000, meta: LIVE })
  const drawn = graph.data?.series.filter((s) => s.points.length > 0) ?? []
  return (
    <Card tight title="Host check, last 24 hours">
      {graph.isPending ? (
        <div className="h-20 animate-pulse rounded bg-raised" />
      ) : graph.isError ? (
        <p className="text-sm text-muted">The graph could not be loaded: {graph.error.message}</p>
      ) : drawn.length === 0 ? (
        <p className="text-sm text-muted">Nothing measured yet.</p>
      ) : (
        <div className="grid gap-5 sm:grid-cols-2">
          {drawn.map((s) => (
            <MiniGraph key={s.metric + s.instance} series={s} from={graph.data.from} to={graph.data.to} />
          ))}
        </div>
      )}
    </Card>
  )
}

/** `short` leaves out what the top of the page says. */
function AboutCard({ host, device, short, onEdit }: { host: Host; device?: KnownDevice | null; short?: boolean; onEdit?: () => void }) {
  const rows: Array<[string, string | null]> = [
    ['Type', hostKind(host.kind).title],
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

interface ServicesTabProps {
  services: ServiceStatus[] | undefined
  error: unknown
  onRetry: () => void
  onAdd?: () => void
}

export function ServicesTab({ services, error, onRetry, onAdd }: ServicesTabProps) {
  if (!services && error) return <ErrorState error={error} what="the services" onRetry={onRetry} />
  if (!services) return <div className="h-40 animate-pulse rounded-xl bg-raised" />
  const add = onAdd && (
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
    <Card title="Services" detail="the worst first" actions={add}>
      <ServiceTable services={services} times />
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

export function SettingsTab({ host, onEdit }: { host: Host; onEdit: () => void }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  return (
    <div className="grid gap-5">
      <div className="grid items-start gap-5 xl:grid-cols-2">
        <AboutCard host={host} onEdit={mayEdit ? onEdit : undefined} />
        <TagsCard host={host.id} />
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
