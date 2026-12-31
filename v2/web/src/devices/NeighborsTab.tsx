import { useState, type ReactNode } from 'react'
import { Link, useSearchParams } from 'react-router'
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
import { Button, Card, buttonClass, cx, type Column } from '../ui'
import { Chip } from '../ui/Chip'
import { ConnectedList } from './ConnectedList'
import { useConnected } from './connected'
import { addLink, bundleSpeed, canAdd, hostKindOf, useNeighbors, whatIs, type Bundle, type Neighbor } from './neighbors'
import { portPath, portState, usePorts } from './ports'

const LINK = 'text-left font-medium text-brand hover:underline'

/** Those that say who they are, or everything that is connected. */
export function NeighborsTab({ host }: { host: Host }) {
  const [params, setParams] = useSearchParams()
  const near = useNeighbors(host.id).data?.neighbors
  const every = useConnected(host.id).data?.stations.length ?? 0
  // Of a device that hears nobody, what is in its tables is all there is.
  const asked = params.get('show')
  const all = asked ? asked === 'all' : near?.length === 0 && every > 0
  const choose = (show: string) =>
    setParams(
      (p) => {
        p.set('show', show)
        return p
      },
      { replace: true },
    )
  const picker = (every > 0 || all) && (
    <div role="group" aria-label="Show" className="flex gap-1">
      {[
        { key: 'neighbors', label: 'Neighbors', count: near?.filter((n) => !n.gone).length ?? 0, on: !all },
        { key: 'all', label: 'All devices', count: every, on: all },
      ].map((o) => (
        <button
          key={o.key}
          type="button"
          aria-pressed={o.on}
          onClick={() => choose(o.key)}
          className={cx('h-9 rounded-md px-3 text-sm', o.on ? 'bg-raised font-medium text-fg' : 'text-muted hover:bg-raised hover:text-fg')}
        >
          {o.label} {o.count}
        </button>
      ))}
    </div>
  )
  return all ? <ConnectedList host={host} picker={picker} /> : <NeighborList host={host} picker={picker} />
}

const KIND = { switch: 'Switch', router: 'Router', access_point: 'Access point', phone: 'Phone', server: 'Server', other: 'Other' }
const FACETS: Facet<Neighbor>[] = [
  { key: 'kind', label: 'Kind', of: (n) => ({ key: n.kind, name: KIND[n.kind] }) },
  { key: 'here', label: 'State', of: (n) => (n.gone ? { key: 'gone', name: 'Gone' } : n.in_sentinel ? { key: 'known', name: 'In Sentinel' } : { key: 'new', name: 'Not in Sentinel' }) },
]
const SEARCH = (n: Neighbor) => [n.port?.name, n.host?.name, n.name, n.its_port, n.address, whatIs(n)]
const VALUES = [
  { key: 'port', value: (n: Neighbor) => n.port?.name },
  { key: 'name', value: (n: Neighbor) => n.host?.name ?? n.name },
  { key: 'its_port', value: (n: Neighbor) => n.its_port },
  { key: 'what', value: whatIs },
  { key: 'address', value: (n: Neighbor) => n.address },
  { key: 'told_by', value: (n: Neighbor) => toldBy(n) },
  { key: 'seen', value: (n: Neighbor) => n.last_seen },
]

/** What the device hears on its ports, and the ports that work as one. */
function NeighborList({ host, picker }: { host: Host; picker: ReactNode }) {
  const all = useNeighbors(host.id)
  const ports = usePorts(host.id).data
  const mayAdd = can(useMe(), 'inventory.edit')
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set())
  const [adding, setAdding] = useState(false)
  const list = useSifted({ rows: all.data?.neighbors, columns: VALUES, facets: FACETS, search: SEARCH })
  if (!all.data && all.isError) return <ErrorState error={all.error} what="the neighbors" onRetry={() => void all.refetch()} />
  const bundles = all.data?.bundles.filter((b) => b.ports.length > 0) ?? []
  const rows = all.data?.neighbors ?? []
  // One that is heard on two ports is still one host. Not those that the filters hide.
  const wanted = [...new Map(list.matching.filter((n) => picked.has(keyOf(n))).filter(canAdd).map((n) => [n.address, n])).values()]
  const here = rows.filter((n) => !n.gone).length
  // Behind a port that is down it may still be there: nobody can hear it.
  const unheard = (n: Neighbor) => {
    const port = !n.gone && ports?.find((p) => p.id === n.port?.id)
    return !!port && portState(port) !== 'up'
  }
  const dim = (n: Neighbor, text: string, more?: string) => <span className={cx('break-words', n.gone && 'text-muted', more)}>{text}</span>
  const looks: Column<Neighbor>[] = [
    {
      key: 'port',
      header: 'Port',
      render: (n) =>
        n.port ? (
          <Link to={portPath(host.id, n.port.id)} className={LINK}>
            {n.port.name}
          </Link>
        ) : (
          '—'
        ),
    },
    {
      key: 'name',
      header: 'Neighbor',
      render: (n) => (
        <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
          {n.host ? (
            <Link to={`/hosts/${n.host.id}`} className={LINK}>
              {n.host.name}
            </Link>
          ) : (
            dim(n, n.name, 'min-w-0')
          )}
          {n.gone ? <Chip kind="plain">Gone</Chip> : !n.in_sentinel && <Chip kind="plain">{n.kind === 'phone' ? 'Phone' : 'Not in Sentinel'}</Chip>}
        </span>
      ),
    },
    { key: 'its_port', header: 'Its port', render: (n) => dim(n, n.its_port || '—') },
    { key: 'what', header: 'What it is', render: (n) => <span title={n.description || undefined}>{dim(n, whatIs(n))}</span> },
    { key: 'address', header: 'Address', render: (n) => dim(n, n.address ?? '—') },
    { key: 'told_by', header: 'Told by', render: (n) => dim(n, toldBy(n)) },
    {
      key: 'seen',
      header: 'Last seen',
      render: (n) =>
        unheard(n) ? (
          <Chip kind="warn">
            ▲ <Time at={n.last_seen} style="relative" />
          </Chip>
        ) : (
          <span className={cx(n.gone && 'text-muted')}>
            <Time at={n.last_seen} style="relative" />
          </span>
        ),
    },
    ...(mayAdd && rows.some((n) => addLink(n, host.folder_id, host.id))
      ? [
          {
            key: 'add',
            header: '',
            align: 'right' as const,
            render: (n: Neighbor) => {
              const to = addLink(n, host.folder_id, host.id)
              return (
                to && (
                  <Link to={to} className={buttonClass('secondary', 'sm')} aria-label={`Add host ${n.name}`}>
                    Add host
                  </Link>
                )
              )
            },
          },
        ]
      : []),
  ]
  const columns = looks.map((c) => ({ ...c, sortValue: VALUES.find((v) => v.key === c.key)?.value }))
  const exportCsv = () => {
    const time = (at: number) => new Date(at * 1000).toISOString().slice(0, 19).replace('T', ' ')
    const table = [
      ['Port', 'Neighbor', 'Its port', 'What it is', 'Address', 'Told by', 'Last seen (UTC)', 'Gone'],
      ...list.matching.map((n) => [n.port?.name ?? '', n.host?.name ?? n.name, n.its_port, n.description || n.kind, n.address ?? '', toldBy(n), time(n.last_seen), n.gone ? 'yes' : 'no']),
    ]
    saveFile(`${fileName(`${host.name} neighbors`)}.csv`, new Blob([csvTable(table)], { type: 'text/csv;charset=utf-8' }))
  }
  return (
    <div className="flex md:h-[calc(100dvh-14.5rem)] md:min-h-[32rem] flex-col gap-4">
      {picker}
      {bundles.length > 0 && <Bundles bundles={bundles} host={host.id} />}
      <div className="min-h-0 flex-1">
        <SiftedView
          list={list}
          facets={FACETS}
          placeholder="Name, port or address"
          label="Neighbors"
          columns={columns}
          rows={rows}
          rowKey={keyOf}
          selection={mayAdd && rows.some(canAdd) ? { selected: picked, onChange: setPicked, nameOf: (n) => n.name, can: canAdd } : undefined}
          loading={all.isPending}
          empty={<EmptyState title="No neighbors heard">Switches, access points and phones that speak LLDP or CDP show here. Both can be turned off on a device.</EmptyState>}
        />
      </div>
      {rows.length > 0 && (
        <div className="flex items-center justify-between gap-3 text-sm text-muted">
          {[here === 1 ? '1 neighbor' : `${here} neighbors`, rows.length > here && `${rows.length - here} gone`].filter(Boolean).join(', ')}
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
          candidates={wanted.map((n) => ({ key: n.address, name: n.name, address: n.address, kind: hostKindOf(n) }))}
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

const keyOf = (n: Neighbor) => `${n.port?.id} ${n.name} ${n.its_port} ${n.told_by.join()} ${n.gone}`

const toldBy = (n: Neighbor) => n.told_by.map((t) => t.toUpperCase()).join(', ')

function Bundles({ bundles, host }: { bundles: Bundle[]; host: number }) {
  return (
    <Card tight title="Link bundles">
      <div className="md:max-h-48 overflow-auto">
        <table className="w-full text-sm" aria-label="Link bundles">
          <thead className="text-left text-xs text-muted">
            <tr className="border-b border-line">
              {['State', 'Bundle', 'To', 'Ports in it', 'Speed'].map((h) => (
                <th key={h} className="py-2 pr-4 font-medium">
                  {h}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {bundles.map((b) => {
              const up = b.ports.filter((p) => p.up).length
              const all = up === b.ports.length
              return (
                <tr key={b.port.id} className="border-b border-line/60 last:border-0">
                  <td className="py-2 pr-4">
                    <Chip kind={all ? 'ok' : up ? 'warn' : 'plain'}>
                      {all ? '✓' : up ? '▲' : '▽'} {up} of {b.ports.length} up
                    </Chip>
                  </td>
                  <td className="py-2 pr-4">
                    <Link to={portPath(host, b.port.id)} className={LINK}>
                      {b.port.name}
                    </Link>
                  </td>
                  <td className="break-words py-2 pr-4">
                    {b.to ? (
                      <Link to={`/hosts/${b.to.id}`} className={LINK}>
                        {b.to.name}
                      </Link>
                    ) : (
                      (b.to_name ?? '—')
                    )}{' '}
                    {b.to_port}
                  </td>
                  <td className="py-2 pr-4">
                    {b.ports.map((p, i) => (
                      <span key={p.id}>
                        {i > 0 && ', '}
                        <Link to={portPath(host, p.id)} className={LINK}>
                          {p.name}
                        </Link>
                        {!p.up && <span className="text-muted"> down</span>}
                      </span>
                    ))}
                  </td>
                  <td className="whitespace-nowrap py-2">{bundleSpeed(b)}</td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </Card>
  )
}
