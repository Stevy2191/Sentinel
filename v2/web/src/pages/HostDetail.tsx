import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useParams, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { ConfigTab } from '../configs/ConfigTab'
import { useHostConfig } from '../configs/configs'
import { useCrumb } from '../app/crumb'
import { usePageTitle } from '../app/page-title'
import { can, useMe } from '../auth/session'
import { hostTarget } from '../downtime/downtime'
import { DowntimeForm } from '../downtime/DowntimeForm'
import { AllDataTab } from '../devices/AllDataTab'
import { InterfacesTab } from '../devices/InterfacesTab'
import { InventoryTab } from '../devices/InventoryTab'
import { NeighborsTab } from '../devices/NeighborsTab'
import { useInventory } from '../devices/inventory'
import { useConnected } from '../devices/connected'
import { useNeighbors } from '../devices/neighbors'
import { useOffers } from '../devices/offers'
import { SnmpDialog } from '../devices/SnmpDialog'
import { troubled, useTunnels } from '../devices/tunnels'
import { TunnelsTab } from '../devices/TunnelsTab'
import { dropping, failing, useIpSla, useQos } from '../devices/ip-sla'
import { IpSlaTab } from '../devices/IpSlaTab'
import { QosTab } from '../devices/QosTab'
import { modelText, versionText } from '../devices/devices'
import { realPorts, useDevice, usePorts } from '../devices/ports'
import { MediaOverview } from '../media/MediaOverview'
import { useMedia } from '../media/media'
import { WatchHistory } from '../media/WatchHistory'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { GraphsTab } from '../graphs/GraphsTab'
import { RemoveAgentDialog } from '../agents/RemoveAgentDialog'
import { useServer } from '../agents/server'
import { DisksTab } from '../agents/DisksTab'
import { NetworkTab } from '../agents/NetworkTab'
import { OldValues } from '../agents/OldValues'
import { ServerOverview } from '../agents/ServerOverview'
import { ServerLinks } from '../agents/ServerLinks'
import { SystemTab } from '../agents/SystemTab'
import { UpFor } from '../agents/UpFor'
import { useTroubles } from '../agents/use-troubles'
import { reachBy, useHost, useHostServices, useHostStatus, useProblems, type Host } from '../host/host'
import { isDevice } from '../host/host-kinds'
import { CloneHostDialog, DeleteHostDialog, EditHostDialog } from '../host/HostDialogs'
import { HistoryTab, OverviewTab, ServicesTab, SettingsTab } from '../host/HostTabs'
import { useHostTools } from '../host/host-tools'
import { HostToolsMenu } from '../host/HostToolsMenu'
import { OnOffDialog } from '../host/OnOffDialog'
import { OpenProblems } from '../host/Problems'
import { ToolResult } from '../host/ToolResult'
import { TypeOffer } from '../host/TypeOffer'
import { TriggersTab } from '../host/TriggersTab'
import { ServiceDialog } from '../service/ServiceDialog'
import { StateBadge } from '../status/StateBadge'
import { Time } from '../time/Time'
import { Chip } from '../ui/Chip'
import { Button, MENU_ITEM, Popover, Tabs, buttonClass, useToast } from '../ui'
import { useHostVirt } from '../virt/virt'

const TABS = ['overview', 'media', 'watched', 'services', 'disks', 'network', 'system', 'interfaces', 'tunnels', 'qos', 'ip-sla', 'neighbors', 'graphs', 'inventory', 'config', 'data', 'triggers', 'history', 'settings'] as const
type Tab = (typeof TABS)[number]
/** Where the values of the agent are shown. */
const TOLD: Tab[] = ['overview', 'disks', 'network', 'system']
type Dialog = 'downtime' | 'edit' | 'clone' | 'delete' | 'paused' | 'disabled' | 'service' | 'snmp' | 'agent'

export function HostDetail() {
  const { id = '' } = useParams()
  const known = /^\d+$/.test(id) ? Number(id) : 0
  const host = useHost(known)
  const outside = useHostStatus(known).data?.outside
  useCrumb(host.data?.name, undefined, outside ? '/outside' : undefined)
  usePageTitle(host.data?.name ?? 'Host')
  if (host.data) return <Detail key={host.data.id} host={host.data} />
  if (host.isError)
    return (
      <ErrorState error={host.error} what="the host" onRetry={() => void host.refetch()} full>
        <Link to="/hosts" className={buttonClass()}>
          All hosts
        </Link>
      </ErrorState>
    )
  return <Loading full />
}

function Detail({ host }: { host: Host }) {
  const [params, setParams] = useSearchParams()
  const [dialog, setDialog] = useState<Dialog | null>(null)
  const me = useMe()
  const mayEdit = can(me, 'inventory.edit')
  const mayAct = can(me, 'problems.act')
  const mayWatch = can(me, 'media.view')
  const status = useHostStatus(host.id).data
  const services = useHostServices(host.id)
  const problems = useProblems(host.id)
  const tab = TABS.find((t) => t === params.get('tab')) ?? 'overview'
  const setTab = (t: string) => setParams(t === 'overview' ? {} : { tab: t }, { replace: true, flushSync: true })
  const list = services.data?.items
  // What it says of itself over SNMP, when it is read that way.
  const device = useDevice(host.id, isDevice(host.kind)).data
  const ports = usePorts(host.id, !!device).data
  const tunnels = useTunnels(host.id, !!device).data
  const qos = useQos(host.id, !!device).data?.classes
  const sla = useIpSla(host.id, !!device).data
  const around = useNeighbors(host.id, !!device).data
  const inventory = useInventory(host.id, !!device).data
  // Quiet devices are asked for only when nobody says who it is.
  const quiet = useConnected(host.id, around?.neighbors.length === 0).data?.stations.length
  const config = useHostConfig(host.id, isDevice(host.kind)).data
  const hasAgent = !!list?.some((s) => s.kind === 'agent')
  const agent = useServer(host.id, hasAgent)
  const server = agent.data
  // Its page is that of a server, also while the agent's part still loads.
  const isServer = hasAgent && server !== null && !agent.isError
  const virt = useHostVirt(host.id).data
  const hasMedia = !!list?.some((s) => s.kind === 'media')
  const media = useMedia(host.id, hasMedia).data
  const trouble = useTroubles(host.id, server, list)
  const tools = useHostTools(host, list)
  // Those two have no tab on a server's page: Services leads to them.
  const inServices = isServer && (tab === 'data' || tab === 'triggers')
  const servicesTab = { key: 'services' as const, label: 'Services', count: list?.length }
  const offers = useOffers(host.id, !!device || hasAgent || hasMedia).data
  // Something to decide about, there or gone.
  const changes = offers ? offers.offers.filter((o) => o.status === 'new').length + offers.gone.length : 0
  const model = (device && [modelText(device.facts), versionText(device.facts)].filter(Boolean).join(' · ')) || server?.os_name || media?.name
  const target = reachBy(host)
  const close = () => setDialog(null)
  const onAdd = mayEdit ? () => setDialog('service') : undefined
  const onSnmp = mayEdit && target && isDevice(host.kind) && !status?.is_sentinel ? () => setDialog('snmp') : undefined
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        {status && <StateBadge of="host" state={status.state} soft={status.soft} services={status.services} />}
        <h1 className="break-all text-2xl font-semibold">{host.name}</h1>
        {status?.in_downtime && (
          <Link to={`/downtimes?host_id=${host.id}`} title="Show the downtime">
            <Chip kind="brand">In downtime</Chip>
          </Link>
        )}
        {status?.runs_at && (
          <Link to="/help/running-at-another-site" title={`It belongs to ${status.site?.name ?? 'another site'}. What does this mean?`}>
            <Chip kind="warn">Running at {status.runs_at.name}</Chip>
          </Link>
        )}
        {status?.outside && (
          <Link to="/outside" title="Show all outside services">
            <Chip kind="plain">Outside service</Chip>
          </Link>
        )}
        {status?.alerts === false && <Chip kind="plain">Alerts off</Chip>}
        <p className="text-sm text-muted">
          {target &&
            (host.web_link ? (
              <a href={host.web_link} target="_blank" rel="noopener noreferrer" title="Open its own web page" className="text-brand hover:underline">
                {target} <span aria-hidden>↗</span>
              </a>
            ) : (
              target
            ))}
          {target && ' · '}
          {model && `${model} · `}
          {status?.is_sentinel && 'This Sentinel server · '}
          <Link to={`/hosts?folder_id=${host.folder_id}`} title="Hosts in this folder" className="hover:text-fg hover:underline">
            {host.folder_path.join(' / ') || 'All hosts'}
          </Link>
          {server && !server.silent && <UpFor host={host.id} />}
          {status?.last_check && (
            <>
              {' · checked '}
              <Time at={status.last_check} style="relative" />
            </>
          )}
        </p>
        <div className="ml-auto flex flex-wrap gap-2">
          {mayEdit && host.state !== 'enabled' && <TurnOn host={host} />}
          <HostToolsMenu host={host} tools={tools} />
          {(mayEdit || (mayAct && !status?.is_sentinel)) && (
            <HostMenu host={host} alerts={status?.alerts} noAgent={!!list && !hasAgent} hasAgent={!!server} mayEdit={mayEdit} mayPlan={mayAct && !status?.is_sentinel} onPick={setDialog} />
          )}
        </div>
      </div>
      <ToolResult host={host} tools={tools} />
      {host.state !== 'enabled' && (
        <p className="rounded-lg light-edge bg-surface px-5 py-3 text-sm">
          <strong className="font-semibold">{host.state === 'paused' ? 'Paused' : 'Disabled'}</strong> since <Time at={host.state_since} />
          {host.state_note && `: ${host.state_note}`}. Nothing is checked meanwhile.
        </p>
      )}
      {host.state === 'enabled' && status && ['down', 'unreachable'].includes(status.state) && !problems.data?.some((p) => !p.closed_at && p.service === '') && (
        <p className="rounded-xl border border-crit/50 bg-surface px-5 py-3 text-sm">{status.output}</p>
      )}
      {problems.data && tab !== 'history' && <OpenProblems problems={problems.data} />}
      {mayEdit && device?.kind && device.kind !== host.kind && <TypeOffer key={device.kind} host={host} kind={device.kind} />}
      <Tabs<Tab>
        label="About this host"
        value={inServices ? 'services' : tab}
        onChange={setTab}
        items={[
          { key: 'overview', label: 'Overview' },
          // On a server that has the agent too, the overview is the server's.
          ...(isServer && media ? [{ key: 'media' as const, label: media.name }] : []),
          ...(isServer
            ? [
                { key: 'disks' as const, label: 'Disks', ...trouble?.disks },
                { key: 'network' as const, label: 'Network', ...trouble?.network },
                { key: 'system' as const, label: 'System services', ...trouble?.system },
              ]
            : [servicesTab]),
          ...(media && mayWatch ? [{ key: 'watched' as const, label: 'Watch history' }] : []),
          ...(ports?.length ? [{ key: 'interfaces' as const, label: 'Interfaces', count: (realPorts(ports).length ? realPorts(ports) : ports).filter((p) => !p.gone).length }] : []),
          ...(tab === 'tunnels' || tunnels?.length ? [{ key: 'tunnels' as const, label: 'VPN tunnels', count: tunnels?.length, bad: troubled(tunnels ?? []) }] : []),
          ...(tab === 'qos' || qos?.length ? [{ key: 'qos' as const, label: 'QoS', bad: dropping(qos ?? []) }] : []),
          ...(tab === 'ip-sla' || sla?.length ? [{ key: 'ip-sla' as const, label: 'IP SLA', count: sla?.length, bad: failing(sla ?? []) }] : []),
          { key: 'graphs', label: 'Graphs' },
          ...(tab === 'config' || config?.system ? [{ key: 'config' as const, label: 'Configuration', bad: config?.broken.length }] : []),
          ...(device && (inventory?.parts.length || inventory?.changes.length) ? [{ key: 'inventory' as const, label: 'Inventory' }] : []),
          ...(tab === 'neighbors' || around?.neighbors.length || quiet || around?.bundles.some((b) => b.ports.length > 0) ? [{ key: 'neighbors' as const, label: 'Neighbors', count: around?.neighbors.filter((n) => !n.gone).length || quiet }] : []),
          ...(isServer ? [] : [...(device || media || virt?.machine || virt?.node || list?.some((s) => s.kind === 'virt') ? [{ key: 'data' as const, label: 'All data', count: changes || undefined }] : []), { key: 'triggers' as const, label: 'Triggers' }]),
          { key: 'history', label: 'History' },
          // A server's page is about the server first, and then about its checks.
          ...(isServer ? [servicesTab] : []),
          { key: 'settings', label: 'Settings' },
        ]}
      >
        {server?.silent && TOLD.includes(tab) && <OldValues server={server} />}
        {inServices && (
          <button type="button" className="mb-4 text-sm text-brand hover:underline" onClick={() => setTab('services')}>
            <span aria-hidden>← </span>What Sentinel checks
          </button>
        )}
        {isServer && !server && TOLD.includes(tab) && <div className="h-60 animate-pulse rounded-xl bg-raised" />}
        {tab === 'overview' && hasMedia && !isServer && media === undefined && <div className="h-60 animate-pulse rounded-xl bg-raised" />}
        {tab === 'overview' && !isServer && !media && !(hasMedia && media === undefined) && <OverviewTab host={host} services={list} device={device} onTab={setTab} onAdd={onAdd} onSnmp={onSnmp} />}
        {tab === 'overview' && server && <ServerOverview host={host.id} server={server} services={list} problems={problems.data} onTab={setTab} />}
        {media && tab === (isServer ? 'media' : 'overview') && <MediaOverview host={host.id} media={media} services={list} problems={problems.data} mayWatch={mayWatch} onTab={setTab} />}
        {media && mayWatch && tab === 'watched' && <WatchHistory host={host.id} name={media.name} />}
        {tab === 'services' && (
          <ServicesTab
            services={list}
            error={services.error}
            onRetry={() => void services.refetch()}
            onAdd={onAdd}
            addAt={isServer && mayEdit ? `/hosts/${host.id}/checks/new` : undefined}
            links={isServer && <ServerLinks host={host.id} changes={changes} onTab={setTab} onSnmp={onSnmp} snmp={!!device} />}
          />
        )}
        {tab === 'disks' && server && <DisksTab host={host.id} server={server} services={list} />}
        {tab === 'network' && server && <NetworkTab host={host.id} />}
        {tab === 'system' && server && <SystemTab host={host.id} server={server} services={list} />}
        {tab === 'interfaces' && <InterfacesTab host={host.id} />}
        {tab === 'tunnels' && <TunnelsTab host={host.id} />}
        {tab === 'qos' && <QosTab host={host.id} />}
        {tab === 'ip-sla' && <IpSlaTab host={host.id} />}
        {tab === 'neighbors' && <NeighborsTab host={host} />}
        {tab === 'graphs' && <GraphsTab host={host.id} device={!!device} />}
        {tab === 'inventory' && device && <InventoryTab host={host} device={device} />}
        {tab === 'config' && <ConfigTab host={host} />}
        {tab === 'data' && <AllDataTab host={host.id} name={host.name} />}
        {tab === 'triggers' && <TriggersTab host={host.id} services={list?.map((s) => s.name) ?? []} />}
        {tab === 'history' && <HistoryTab host={host.id} />}
        {tab === 'settings' && <SettingsTab host={host} server={server} device={device} onEdit={() => setDialog('edit')} />}
      </Tabs>
      {dialog === 'service' && <ServiceDialog host={host.id} onClose={close} />}
      {dialog === 'snmp' && <SnmpDialog host={host} onClose={close} />}
      {dialog === 'downtime' && <DowntimeForm targets={[hostTarget(host)]} onClose={close} />}
      {dialog === 'edit' && <EditHostDialog host={host} onClose={close} />}
      {dialog === 'clone' && <CloneHostDialog host={host} onClose={close} />}
      {dialog === 'agent' && server && <RemoveAgentDialog agent={server.agent_id} name={host.name} os={server.os} osName={server.os_name} onClose={close} />}
      {dialog === 'delete' && <DeleteHostDialog host={host} services={list?.length ?? 0} agent={server} onClose={close} />}
      {(dialog === 'paused' || dialog === 'disabled') && <OnOffDialog path={`/hosts/${host.id}`} name={host.name} to={dialog} onClose={close} />}
    </div>
  )
}

interface HostMenuProps {
  host: Host
  alerts?: boolean
  noAgent: boolean
  hasAgent: boolean
  mayEdit: boolean
  /** Planned downtime. */
  mayPlan: boolean
  onPick: (d: Dialog) => void
}

function HostMenu({ host, alerts, noAgent, hasAgent, mayEdit, mayPlan, onPick }: HostMenuProps) {
  const client = useQueryClient()
  const toast = useToast()
  const tell = useMutation({
    mutationFn: (on: boolean) => api('PUT', `/hosts/${host.id}/alerts`, { on }),
    onSuccess: async (_, on) => {
      await client.invalidateQueries()
      toast.push({ kind: 'success', title: on ? 'Alerts are on' : 'Alerts are off', detail: on ? undefined : 'It is still checked, but nobody is told about its problems.' })
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Could not change the alerts', detail: e.message }),
  })
  const change: Array<{ key: Dialog; label: string }> = [
    { key: 'clone', label: 'Clone…' },
    ...(host.state !== 'paused' ? [{ key: 'paused' as const, label: 'Pause…' }] : []),
    ...(host.state !== 'disabled' ? [{ key: 'disabled' as const, label: 'Disable…' }] : []),
  ]
  return (
    <Popover label="More" title="More actions">
      {(close) => {
        const item = (label: string, run: () => void) => (
          <li key={label}>
            <button
              type="button"
              className={MENU_ITEM}
              onClick={() => {
                close()
                run()
              }}
            >
              {label}
            </button>
          </li>
        )
        return (
          <ul>
            {mayEdit && item('Edit…', () => onPick('edit'))}
            {mayPlan && item('Plan downtime…', () => onPick('downtime'))}
            {mayEdit && noAgent && host.kind === 'device' && (
              <li>
                <Link to={`/config/hosts/new?what=server&host=${host.id}`} className={MENU_ITEM}>
                  Install the agent
                </Link>
              </li>
            )}
            {mayEdit && change.map((c) => item(c.label, () => onPick(c.key)))}
            {mayEdit && alerts !== undefined && item(alerts ? 'Turn alerts off' : 'Turn alerts on', () => tell.mutate(!alerts))}
            {mayEdit && hasAgent && item('Remove the agent…', () => onPick('agent'))}
            {mayEdit && item('Delete…', () => onPick('delete'))}
          </ul>
        )
      }}
    </Popover>
  )
}

function TurnOn({ host }: { host: Host }) {
  const client = useQueryClient()
  const toast = useToast()
  const on = useMutation({
    mutationFn: () => api('POST', `/hosts/${host.id}/state`, { state: 'enabled' }),
    onSuccess: () => client.invalidateQueries(),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not turn it on', detail: e.message }),
  })
  return (
    <Button variant="primary" busy={on.isPending} onClick={() => on.mutate()}>
      Turn on
    </Button>
  )
}
