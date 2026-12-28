import { useMemo, useState } from 'react'
import { Link, useNavigate } from 'react-router'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { PORT_ROLES } from '../inventory/settings'
import { useListState } from '../list/list-state'
import { bits, formatValue } from '../status/graph'
import { Button, Select, Table, TextInput, cx, type Column } from '../ui'
import { Load } from './Load'
import { MonthsDialog } from './MonthsDialog'
import { PortsDialog } from './PortsDialog'
import { PortState } from './PortState'
import { poeShort } from './optic'
import { byPort, useNeighbors, type Neighbor } from './neighbors'
import { MAX_TOGETHER, errorsOf, loadOf, notTwice, portPath, portState, realPorts, usePorts, type Port, type Role } from './ports'

const rate = (v: number | null | undefined) => (v === null || v === undefined ? '—' : <span className="whitespace-nowrap">{bits(v)}</span>)

const columnsOf = (host: number, near: Map<number, Neighbor[]>, watched: (p: Port) => boolean): Column<Port>[] => [
  { key: 'state', header: 'State', phone: 'mark', width: 'w-24', sortValue: portState, render: (p) => <PortState state={portState(p)} /> },
  {
    key: 'name',
    phone: 'title',
    header: 'Port',
    render: (p) => (
      <Link to={portPath(host, p.id)} className="font-medium text-brand hover:underline" onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.stopPropagation()}>
        {p.name || p.long_name}
      </Link>
    ),
  },
  { key: 'description', header: 'Description', sortValue: (p) => p.description, render: (p) => <span className="line-clamp-2 break-words">{p.description || '—'}</span> },
  {
    key: 'connected',
    header: 'Connected to',
    sortValue: (p) => nameOn(near, p),
    render: (p) => {
      const [n, ...more] = near.get(p.id) ?? []
      if (!n) return '—'
      return (
        <span className="break-words">
          {n.host ? (
            <Link to={`/hosts/${n.host.id}`} className="font-medium text-brand hover:underline" onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.stopPropagation()}>
              {n.host.name}
            </Link>
          ) : (
            n.name
          )}{' '}
          {more.length > 0 ? `and ${more.length} more` : n.its_port}
        </span>
      )
    },
  },
  { key: 'vlan', header: 'VLAN', phone: 'small', sortValue: (p) => p.vlan, render: (p) => p.vlan ?? '—' },
  { key: 'speed', header: 'Speed', phone: 'small', sortValue: (p) => p.speed_bps, render: (p) => rate(portState(p) === 'up' && p.speed_bps ? p.speed_bps : null) },
  { key: 'in', header: 'In', phone: 'small', align: 'right', sortValue: (p) => p.values['port.in'], render: (p) => rate(p.values['port.in']) },
  { key: 'out', header: 'Out', phone: 'small', align: 'right', sortValue: (p) => p.values['port.out'], render: (p) => rate(p.values['port.out']) },
  { key: 'load', header: 'Load', phone: 'small', sortValue: loadOf, render: (p) => <Load percent={loadOf(p)} /> },
  { key: 'poe', header: 'PoE', phone: 'small', align: 'right', sortValue: (p) => p.values['port.poe_power'], render: (p) => <span className={cx('whitespace-nowrap', p.poe === 'fault' && 'text-warn')}>{poeShort(p)}</span> },
  {
    key: 'errors',
    header: 'Errors',
    phone: 'small',
    align: 'right',
    sortValue: errorsOf,
    render: (p) => {
      const n = errorsOf(p)
      return n === null ? '—' : n > 0 && n < 0.1 ? '<0.1/s' : formatValue(n, '/s')
    },
  },
  { key: 'alerts', header: 'Alerts', phone: 'small', sortValue: (p) => (watched(p) ? 1 : 0), render: (p) => (watched(p) ? 'On' : <span className="text-muted">Off</span>) },
]

const nameOn = (near: Map<number, Neighbor[]>, p: Port) => near.get(p.id)?.map((n) => n.host?.name ?? n.name).join(' ') ?? ''

// The tab itself is in the address too.
const FILTERS = ['tab', 'q', 'state', 'role', 'show'] as const

/** The ports of a device: whether they are up, and what goes through them. */
export function InterfacesTab({ host }: { host: number }) {
  const ports = usePorts(host)
  const navigate = useNavigate()
  const { state: list, setFilters } = useListState(FILTERS, [])
  const { q, state, role } = list.filters
  const kind = list.filters.show === 'all' ? 'all' : 'real'
  const near = useNeighbors(host).data
  const on = useMemo(() => byPort(near?.neighbors ?? []), [near])
  const mayEdit = can(useMe(), 'inventory.edit')
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set())
  const [dialog, setDialog] = useState<'change' | 'months' | null>(null)
  const rows = useMemo(() => {
    const typed = q.trim().toLowerCase()
    const all = ports.data ?? []
    const real = realPorts(all)
    return (kind === 'all' || real.length === 0 ? all : real).filter(
      (p) =>
        (state ? portState(p) === state : !p.gone) &&
        (!role || (p.role_set && p.role === role)) &&
        (!typed || [p.name, p.long_name, p.description, nameOn(on, p)].some((t) => t.toLowerCase().includes(typed))),
    )
  }, [ports.data, q, state, role, kind, on])
  if (!ports.data && ports.isError) return <ErrorState error={ports.error} what="the interfaces" onRetry={() => void ports.refetch()} />
  // A column that would be empty all the way down is left out.
  const empty = [...(ports.data?.some((p) => p.vlan !== null) ? [] : ['vlan']), ...(on.size > 0 ? [] : ['connected']), ...(ports.data?.some((p) => poeShort(p) !== '—') ? [] : ['poe'])]
  // A bundle speaks for its ports.
  const alone = new Set((ports.data ?? []).filter((p) => p.service_id !== null).map((p) => p.id))
  const watched = (p: Port) => alone.has(p.id) || (p.bundle !== null && alone.has(p.bundle))
  const columns = columnsOf(host, on, watched).filter((c) => !empty.includes(c.key))
  // Only what a person said a port is for.
  const roles = [...new Set((ports.data ?? []).filter((p) => p.role_set).map((p) => p.role))]
  // Only what is on the screen is changed.
  const chosen = rows.filter((p) => !p.gone && ticked.has(String(p.id)))
  const together = notTwice(chosen)
  return (
    <div className="flex md:h-[calc(100dvh-14.5rem)] md:min-h-96 flex-col gap-4">
      <div className="flex flex-wrap items-end gap-3">
        <div className="w-full sm:w-64">
          <TextInput label="Search" type="search" value={q} onChange={(e) => setFilters({ q: e.target.value })} placeholder="Port, description or neighbor" />
        </div>
        <Select
          label="State"
          value={state}
          onChange={(e) => setFilters({ state: e.target.value })}
          options={[
            { value: '', label: 'Any' },
            { value: 'up', label: 'Up' },
            { value: 'down', label: 'Down' },
            { value: 'off', label: 'Turned off' },
            { value: 'gone', label: 'Gone' },
          ]}
        />
        {(roles.length > 0 || role) && (
          <Select
            label="Role"
            value={role}
            onChange={(e) => setFilters({ role: e.target.value })}
            options={[{ value: '', label: 'Any' }, ...(Object.keys(PORT_ROLES) as Role[]).filter((r) => roles.includes(r)).map((r) => ({ value: r, label: PORT_ROLES[r] ?? r }))]}
          />
        )}
        {realPorts(ports.data ?? []).length > 0 && (
          <Select
            label="Show"
            value={kind}
            onChange={(e) => setFilters({ show: e.target.value === 'all' ? 'all' : '' })}
            options={[
              { value: 'real', label: 'Ports' },
              { value: 'all', label: 'Ports, VLANs and tunnels' },
            ]}
          />
        )}
        {chosen.length > 0 ? (
          <div className="ml-auto flex items-center gap-2 text-sm">
            <span className="text-muted">{chosen.length} selected</span>
            <Button variant="ghost" onClick={() => setTicked(new Set())}>
              Clear
            </Button>
            <Button disabled={together.length > MAX_TOGETHER} title={together.length > MAX_TOGETHER ? `At most ${MAX_TOGETHER} ports` : undefined} onClick={() => setDialog('months')}>
              Traffic by month
            </Button>
            {mayEdit && <Button onClick={() => setDialog('change')}>Change role or alerts</Button>}
          </div>
        ) : (
          <p className="ml-auto pb-2 text-sm text-muted">{ports.data && `${rows.length} of ${ports.data.length}`}</p>
        )}
      </div>
      <div className="min-h-0 flex-1">
        <Table tight label="Interfaces" columns={columns} rows={rows} selection={{ selected: ticked, onChange: setTicked, nameOf: (p) => p.name }} rowKey={(p) => String(p.id)} loading={ports.isPending} onRowClick={(p) => navigate(portPath(host, p.id))} empty={<EmptyState title="No interfaces match">Clear the search or choose another state.</EmptyState>} />
      </div>
      {dialog === 'change' && (
        <PortsDialog
          host={host}
          ports={chosen}
          onClose={() => setDialog(null)}
          onDone={() => {
            setDialog(null)
            setTicked(new Set())
          }}
        />
      )}
      {dialog === 'months' && <MonthsDialog host={host} ports={together} onClose={() => setDialog(null)} />}
    </div>
  )
}
