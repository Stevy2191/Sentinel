import { useMemo, useState } from 'react'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { bits, formatValue } from '../status/graph'
import { Select, Table, TextInput, type Column } from '../ui'
import { Load } from './Load'
import { PortDialog } from './PortDialog'
import { PortState } from './PortState'
import { errorsOf, loadOf, portState, realPorts, usePorts, type Port } from './ports'

const rate = (v: number | null | undefined) => (v === null || v === undefined ? '—' : bits(v))

const COLUMNS: Column<Port>[] = [
  { key: 'state', header: 'State', width: 'w-28', sortValue: portState, render: (p) => <PortState state={portState(p)} /> },
  { key: 'name', header: 'Port', render: (p) => <span className="font-medium text-brand">{p.name}</span> },
  { key: 'description', header: 'Description', sortValue: (p) => p.description, render: (p) => <span className="line-clamp-2 break-words">{p.description || '—'}</span> },
  { key: 'vlan', header: 'VLAN', sortValue: (p) => p.vlan, render: (p) => p.vlan ?? '—' },
  { key: 'speed', header: 'Speed', sortValue: (p) => p.speed_bps, render: (p) => (portState(p) === 'up' && p.speed_bps ? bits(p.speed_bps) : '—') },
  { key: 'in', header: 'In', align: 'right', sortValue: (p) => p.values['port.in'], render: (p) => rate(p.values['port.in']) },
  { key: 'out', header: 'Out', align: 'right', sortValue: (p) => p.values['port.out'], render: (p) => rate(p.values['port.out']) },
  { key: 'load', header: 'Load', sortValue: loadOf, render: (p) => <Load percent={loadOf(p)} /> },
  {
    key: 'errors',
    header: 'Errors',
    align: 'right',
    sortValue: errorsOf,
    render: (p) => {
      const n = errorsOf(p)
      return n === null ? '—' : n > 0 && n < 0.1 ? '<0.1/s' : formatValue(n, '/s')
    },
  },
]

/** The ports of a device: whether they are up, and what goes through them. */
export function InterfacesTab({ host }: { host: number }) {
  const ports = usePorts(host)
  const [q, setQ] = useState('')
  const [state, setState] = useState('')
  const [kind, setKind] = useState<'real' | 'all'>('real')
  const [open, setOpen] = useState<number | null>(null)
  const rows = useMemo(() => {
    const typed = q.trim().toLowerCase()
    const all = ports.data ?? []
    const real = realPorts(all)
    return (kind === 'all' || real.length === 0 ? all : real).filter(
      (p) =>
        (state ? portState(p) === state : !p.gone) &&
        (!typed || [p.name, p.long_name, p.description].some((t) => t.toLowerCase().includes(typed))),
    )
  }, [ports.data, q, state, kind])
  if (!ports.data && ports.isError) return <ErrorState error={ports.error} what="the interfaces" onRetry={() => void ports.refetch()} />
  const columns = ports.data?.some((p) => p.vlan !== null) ? COLUMNS : COLUMNS.filter((c) => c.key !== 'vlan')
  const shown = ports.data?.find((p) => p.id === open)
  return (
    <div className="flex h-[calc(100dvh-14.5rem)] min-h-96 flex-col gap-4">
      <div className="flex flex-wrap items-end gap-3">
        <div className="w-full sm:w-64">
          <TextInput label="Search" type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Port or description" />
        </div>
        <Select
          label="State"
          value={state}
          onChange={(e) => setState(e.target.value)}
          options={[
            { value: '', label: 'Any' },
            { value: 'up', label: 'Up' },
            { value: 'down', label: 'Down' },
            { value: 'off', label: 'Turned off' },
            { value: 'gone', label: 'Gone' },
          ]}
        />
        {realPorts(ports.data ?? []).length > 0 && (
          <Select
            label="Show"
            value={kind}
            onChange={(e) => setKind(e.target.value as 'real' | 'all')}
            options={[
              { value: 'real', label: 'Ports' },
              { value: 'all', label: 'Ports, VLANs and tunnels' },
            ]}
          />
        )}
        <p className="ml-auto pb-2 text-sm text-muted">{ports.data && `${rows.length} of ${ports.data.length}`}</p>
      </div>
      <div className="min-h-0 flex-1">
        <Table label="Interfaces" columns={columns} rows={rows} rowKey={(p) => String(p.id)} loading={ports.isPending} onRowClick={(p) => setOpen(p.id)} empty={<EmptyState title="No interfaces match">Clear the search or choose another state.</EmptyState>} />
      </div>
      {shown && <PortDialog host={host} port={shown} onClose={() => setOpen(null)} />}
    </div>
  )
}
