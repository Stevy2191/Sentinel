import { useState } from 'react'
import { Link } from 'react-router'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { fileName, save as saveFile } from '../graphs/export'
import { csvTable } from '../graphs/csv'
import type { Host } from '../host/host'
import { Time } from '../time/Time'
import { Button, Card, Table, buttonClass, cx, type Column } from '../ui'
import { Chip } from '../ui/Chip'
import { PortDialog } from './PortDialog'
import { addLink, bundleSpeed, useNeighbors, whatIs, type Bundle, type Neighbor } from './neighbors'
import { portState, usePorts } from './ports'

const LINK = 'text-left font-medium text-brand hover:underline'

/** What the device hears on its ports, and the ports that work as one. */
export function NeighborsTab({ host }: { host: Host }) {
  const all = useNeighbors(host.id)
  const ports = usePorts(host.id).data
  const mayAdd = can(useMe(), 'inventory.edit')
  const [open, setOpen] = useState<number | null>(null)
  if (!all.data && all.isError) return <ErrorState error={all.error} what="the neighbors" onRetry={() => void all.refetch()} />
  const bundles = all.data?.bundles.filter((b) => b.ports.length > 0) ?? []
  const rows = all.data?.neighbors ?? []
  const here = rows.filter((n) => !n.gone).length
  const shown = ports?.find((p) => p.id === open)
  // Behind a port that is down it may still be there: nobody can hear it.
  const unheard = (n: Neighbor) => {
    const port = !n.gone && ports?.find((p) => p.id === n.port?.id)
    return !!port && portState(port) !== 'up'
  }
  const dim = (n: Neighbor, text: string, more?: string) => <span className={cx('break-words', n.gone && 'text-muted', more)}>{text}</span>
  const columns: Column<Neighbor>[] = [
    {
      key: 'port',
      header: 'Port',
      render: (n) =>
        n.port ? (
          <button type="button" className={LINK} onClick={() => setOpen(n.port?.id ?? null)}>
            {n.port.name}
          </button>
        ) : (
          '—'
        ),
    },
    {
      key: 'name',
      header: 'Neighbor',
      sortValue: (n) => n.host?.name ?? n.name,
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
    { key: 'its_port', header: 'Its port', sortValue: (n) => n.its_port, render: (n) => dim(n, n.its_port || '—') },
    { key: 'what', header: 'What it is', sortValue: whatIs, render: (n) => <span title={whatIs(n)}>{dim(n, whatIs(n), 'line-clamp-2')}</span> },
    { key: 'address', header: 'Address', render: (n) => dim(n, n.address ?? '—') },
    { key: 'told_by', header: 'Told by', render: (n) => dim(n, toldBy(n)) },
    {
      key: 'seen',
      header: 'Last seen',
      sortValue: (n) => n.last_seen,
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
    ...(mayAdd && rows.some((n) => addLink(n, host.folder_id))
      ? [
          {
            key: 'add',
            header: '',
            align: 'right' as const,
            render: (n: Neighbor) => {
              const to = addLink(n, host.folder_id)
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
  const exportCsv = () => {
    const time = (at: number) => new Date(at * 1000).toISOString().slice(0, 19).replace('T', ' ')
    const table = [
      ['Port', 'Neighbor', 'Its port', 'What it is', 'Address', 'Told by', 'Last seen (UTC)', 'Gone'],
      ...rows.map((n) => [n.port?.name ?? '', n.host?.name ?? n.name, n.its_port, n.description || n.kind, n.address ?? '', toldBy(n), time(n.last_seen), n.gone ? 'yes' : 'no']),
    ]
    saveFile(`${fileName(`${host.name} neighbors`)}.csv`, new Blob([csvTable(table)], { type: 'text/csv;charset=utf-8' }))
  }
  return (
    <div className="flex h-[calc(100dvh-14.5rem)] min-h-[32rem] flex-col gap-4">
      {bundles.length > 0 && <Bundles bundles={bundles} onOpen={setOpen} />}
      <div className="min-h-0 flex-1">
        <Table
          label="Neighbors"
          columns={columns}
          rows={rows}
          rowKey={(n) => `${n.port?.id} ${n.name} ${n.its_port} ${n.told_by.join()} ${n.gone}`}
          loading={all.isPending}
          empty={<EmptyState title="No neighbors heard">Switches, access points and phones that speak LLDP or CDP show here. Both can be turned off on a device.</EmptyState>}
        />
      </div>
      {rows.length > 0 && (
        <div className="flex items-center justify-between gap-3 text-sm text-muted">
          {[here === 1 ? '1 neighbor' : `${here} neighbors`, rows.length > here && `${rows.length - here} gone`].filter(Boolean).join(', ')}
          <Button size="sm" onClick={exportCsv}>
            Export CSV
          </Button>
        </div>
      )}
      {shown && <PortDialog host={host.id} port={shown} onClose={() => setOpen(null)} />}
    </div>
  )
}

const toldBy = (n: Neighbor) => n.told_by.map((t) => t.toUpperCase()).join(', ')

function Bundles({ bundles, onOpen }: { bundles: Bundle[]; onOpen: (port: number) => void }) {
  return (
    <Card tight title="Link bundles">
      <div className="max-h-48 overflow-auto">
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
                    <button type="button" className={LINK} onClick={() => onOpen(b.port.id)}>
                      {b.port.name}
                    </button>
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
                        <button type="button" className={LINK} onClick={() => onOpen(p.id)}>
                          {p.name}
                        </button>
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
