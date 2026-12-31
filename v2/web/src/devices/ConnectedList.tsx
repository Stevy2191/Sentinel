import { Fragment, useMemo, useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { AddSeveralDialog } from '../add/AddSeveralDialog'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { fileName, save as saveFile } from '../graphs/export'
import { csvTable } from '../graphs/csv'
import type { Host } from '../host/host'
import { SiftedView } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { useSifted } from '../list/use-sifted'
import { Time } from '../time/Time'
import { Button, buttonClass, type Column } from '../ui'
import { addStationLink, finds, nameOf, onEachPort, useConnected, wayTo, type Station } from './connected'
import { portPath } from './ports'

const LINK = 'font-medium text-brand hover:underline'

const FACETS: Facet<Station>[] = [
  { key: 'port', label: 'Port', none: 'No port', of: (s) => s.port && { key: String(s.port.id), name: s.port.name } },
  { key: 'vlan', label: 'VLAN', none: 'Not known', of: (s) => (s.vlan === null ? null : { key: String(s.vlan), name: String(s.vlan), order: s.vlan }) },
  { key: 'maker', label: 'Maker', none: 'Not known', of: (s) => (s.maker ? { key: s.maker, name: s.maker } : null) },
  { key: 'here', label: 'Device', of: (s) => (s.in_sentinel ? { key: 'known', name: 'In Sentinel' } : { key: 'new', name: 'Not in Sentinel' }) },
]
const VALUES = [
  { key: 'port', value: (s: Station) => s.port?.name },
  { key: 'name', value: nameOf },
  { key: 'address', value: (s: Station) => s.addresses[0]?.address },
  { key: 'maker', value: (s: Station) => s.maker },
  { key: 'mac', value: (s: Station) => s.mac },
  { key: 'vlan', value: (s: Station) => s.vlan },
  { key: 'seen', value: (s: Station) => s.seen },
]

/** Everything in the tables of a device, by port, also what does not say who
 * it is. `picker` chooses between this list and the neighbors. */
export function ConnectedList({ host, picker }: { host: Host; picker: ReactNode }) {
  const all = useConnected(host.id)
  const mayAdd = can(useMe(), 'inventory.edit')
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set())
  const [adding, setAdding] = useState(false)
  const stations = useMemo(() => all.data?.stations ?? [], [all.data])
  const onPort = useMemo(() => onEachPort(stations), [stations])
  const list = useSifted({ rows: stations, columns: VALUES, facets: FACETS, fits: finds })
  const rows = list.matching
  if (!all.data && all.isError) return <ErrorState error={all.error} what="what is connected" onRetry={() => void all.refetch()} />
  const way = (s: Station) => wayTo(s, (s.port && onPort.get(s.port.id)) || 1)
  const add = (s: Station) => (mayAdd ? addStationLink(s, host.folder_id, host.id) : null)
  const canAdd = (s: Station) => add(s) !== null
  // Only what is on the screen is added; two of one address are one host.
  const wanted = [...new Map(rows.filter((s) => picked.has(s.mac) && canAdd(s)).map((s) => [s.addresses[0]?.address ?? '', s])).entries()]
  const known: Column<Station>[] = [
    {
      key: 'port',
      header: 'Port',
      render: (s) => (
        <>
          {s.port ? (
            <Link to={portPath(host.id, s.port.id)} className={LINK}>
              {s.port.name}
            </Link>
          ) : (
            '—'
          )}
          {way(s) && <span className="block break-words text-xs text-muted">{way(s)}</span>}
        </>
      ),
    },
    {
      key: 'name',
      header: 'Name',
      render: (s) =>
        s.host ? (
          <span className="break-words">
            {[s.host, ...s.also].map((h, i) => (
              <Fragment key={h.id}>
                {i > 0 && ', '}
                <Link to={`/hosts/${h.id}`} className={LINK}>
                  {h.name}
                </Link>
              </Fragment>
            ))}
          </span>
        ) : (
          <span className="break-words">{nameOf(s) ?? <span className="text-muted">No name</span>}</span>
        ),
    },
    {
      key: 'address',
      header: 'Address',
      render: (s) => <span title={s.addresses.map((a) => a.address).join('\n') || undefined}>{s.addresses[0]?.address ?? '—'}{s.addresses.length > 1 && <span className="text-muted"> and {s.addresses.length - 1} more</span>}</span>,
    },
    { key: 'maker', header: 'Maker', render: (s) => s.maker ?? <span className="text-muted">{s.made_up ? 'Hidden by the device' : '—'}</span> },
    { key: 'mac', header: 'MAC address', render: (s) => <span className="whitespace-nowrap font-mono text-xs">{s.mac}</span> },
    { key: 'vlan', header: 'VLAN', render: (s) => s.vlan ?? '—' },
    { key: 'seen', header: 'Last seen', render: (s) => <Time at={s.seen} style="relative" /> },
  ]
  const columns: Column<Station>[] = known.filter((c) => c.key !== 'vlan' || stations.some((s) => s.vlan !== null)).map((c) => ({ ...c, sortValue: VALUES.find((v) => v.key === c.key)?.value }))
  if (rows.some(canAdd))
    columns.push({
      key: 'add',
      header: '',
      align: 'right',
      render: (s) => {
        const to = add(s)
        return (
          to && (
            <Link to={to} className={buttonClass('secondary', 'sm')} aria-label={`Add host ${nameOf(s) ?? s.addresses[0]?.address}`}>
              Add host
            </Link>
          )
        )
      },
    })
  const exportCsv = () => {
    const time = (at: number) => new Date(at * 1000).toISOString().slice(0, 19).replace('T', ' ')
    const table = [
      ['Port', 'How', 'Name', 'Addresses', 'Maker', 'MAC address', 'VLAN', 'There since (UTC)', 'Last seen (UTC)'],
      ...rows.map((s) => [s.port?.name ?? '', way(s), s.host ? [s.host, ...s.also].map((h) => h.name).join(', ') : (nameOf(s) ?? ''), s.addresses.map((a) => a.address).join(' '), s.maker ?? '', s.mac, s.vlan === null ? '' : String(s.vlan), time(s.since), time(s.seen)]),
    ]
    saveFile(`${fileName(`${host.name} connected devices`)}.csv`, new Blob([csvTable(table)], { type: 'text/csv;charset=utf-8' }))
  }
  return (
    <div className="flex md:h-[calc(100dvh-14.5rem)] md:min-h-[32rem] flex-col gap-4">
      {picker}
      <div className="min-h-0 flex-1">
        <SiftedView
          list={list}
          facets={FACETS}
          placeholder="Name, address, MAC, maker or port"
          label="All devices"
          columns={columns}
          rows={stations}
          rowKey={(s) => s.mac}
          selection={rows.some(canAdd) ? { selected: picked, onChange: setPicked, nameOf: (s) => nameOf(s) ?? s.mac, can: canAdd } : undefined}
          loading={all.isPending}
          empty={<EmptyState title="No devices yet">They show once Sentinel has read the MAC or ARP table of this device, which it does every five minutes.</EmptyState>}
        />
      </div>
      {stations.length > 0 && (
        <div className="flex items-center justify-between gap-3 text-sm text-muted">
          {rows.length === stations.length ? `${rows.length} ${rows.length === 1 ? 'device' : 'devices'}` : `${rows.length} of ${stations.length} devices`}
          <span className="ml-auto flex gap-2">
            {wanted.length > 0 && (
              <Button size="sm" variant="primary" onClick={() => setAdding(true)}>
                {wanted.length === 1 ? 'Add 1 host' : `Add ${wanted.length} hosts`}
              </Button>
            )}
            <Button size="sm" onClick={exportCsv}>
              Export CSV
            </Button>
          </span>
        </div>
      )}
      {adding && (
        <AddSeveralDialog
          candidates={wanted.map(([address, s]) => ({ key: address, name: nameOf(s) ?? address, address, kind: 'device' }))}
          folder={host.folder_id}
          onClose={() => {
            setAdding(false)
            setPicked(new Set())
          }}
        />
      )}
    </div>
  )
}
