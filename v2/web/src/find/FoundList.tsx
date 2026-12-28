import { Link } from 'react-router'
import { csvTable } from '../graphs/csv'
import { save as saveFile } from '../graphs/export'
import { Time } from '../time/Time'
import { Button, Table, type Column } from '../ui'
import { makerOf, nameOf, placeText, wayTo, type Found, type Line } from './find'
import { Where } from './FoundDetail'

const LINK = 'font-medium text-brand hover:underline'

/** Where a click on a device goes; a host that nothing has seen has only its page. */
const linkOf = (d: Found, q: string) => (d.mac ? `/tools/find?${new URLSearchParams({ q, mac: d.mac })}` : `/hosts/${d.host?.id}`)

function columnsFor<T>(device: (row: T) => Found | null, q: (row: T) => string): Column<T>[] {
  const of = (f: (d: Found) => string | number | null | undefined) => (row: T) => {
    const d = device(row)
    return d && f(d)
  }
  return [
    {
      key: 'name',
      header: 'Name',
      sortValue: of(nameOf),
      render: (row) => {
        const d = device(row)
        if (!d) return <span className="text-muted">Not found</span>
        return (
          <Link to={linkOf(d, q(row))} className={LINK}>
            {nameOf(d) ?? d.addresses[0]?.address ?? d.mac}
          </Link>
        )
      },
    },
    { key: 'address', header: 'Address', sortValue: of((d) => d.addresses[0]?.address), render: (row) => device(row)?.addresses.map((a) => a.address).join(', ') || '—' },
    { key: 'mac', header: 'MAC address', sortValue: of((d) => d.mac), render: (row) => <span className="whitespace-nowrap font-mono text-xs">{device(row)?.mac ?? '—'}</span> },
    { key: 'maker', header: 'Maker', sortValue: of(makerOf), render: of((d) => makerOf(d) ?? '—') },
    {
      key: 'where',
      header: 'Plugged into',
      sortValue: of((d) => placeText(d.place)),
      render: (row) => {
        const place = device(row)?.place
        return place ? <Where place={place} /> : '—'
      },
    },
    { key: 'vlan', header: 'VLAN', sortValue: of((d) => d.place?.vlan), render: of((d) => d.place?.vlan ?? '—') },
    {
      key: 'seen',
      header: 'Last seen',
      sortValue: of((d) => d.place?.seen),
      render: (row) => {
        const place = device(row)?.place
        return place ? <Time at={place.seen} style="relative" /> : '—'
      },
    },
  ]
}

/** What fits a search. */
export function FoundList({ devices, more, q }: { devices: Found[]; more: boolean; q: string }) {
  return (
    <Frame label="Found" rows={devices} columns={columnsFor((d: Found) => d, () => q)} rowKey={(d) => d.mac ?? `host ${d.host?.id}`} count={more ? `The first ${devices.length}. Type more of it to see fewer.` : `${devices.length} devices`} csv={() => devices.map((d) => cells(d))} />
  )
}

/** What the lines of a list are. */
export function LineList({ lines }: { lines: Line[] }) {
  const columns: Column<Line & { n: number }>[] = [
    {
      key: 'asked',
      header: 'Looked for',
      sortValue: (l) => l.asked,
      render: (l) => (
        <>
          <span className="break-all">{l.asked}</span>
          {l.others > 0 && (
            <Link to={`/tools/find?${new URLSearchParams({ q: l.asked })}`} className="block text-xs text-brand hover:underline">
              {l.others === 1 ? '1 other fits' : `${l.others} others fit`}
            </Link>
          )}
        </>
      ),
    },
    ...columnsFor((l: Line & { n: number }) => l.device, (l) => l.asked),
  ]
  const found = lines.filter((l) => l.device).length
  return (
    <Frame label="Your list" rows={lines.map((l, n) => ({ ...l, n }))} columns={columns} rowKey={(l) => String(l.n)} count={`${found} of ${lines.length} found`} first="Looked for" csv={() => lines.map((l) => [l.asked, ...(l.device ? cells(l.device) : ['Not found'])])} />
  )
}

const HEAD = ['Name', 'Addresses', 'MAC address', 'Maker', 'Serial number', 'Plugged into', 'How', 'Room', 'Wall jack', 'VLAN', 'There since (UTC)', 'Last seen (UTC)']

function cells(d: Found): string[] {
  const time = (at: number | undefined) => (at === undefined ? '' : new Date(at * 1000).toISOString().slice(0, 19).replace('T', ' '))
  const p = d.place
  return [nameOf(d) ?? '', d.addresses.map((a) => a.address).join(' '), d.mac ?? '', d.maker ?? '', d.serial ?? '', placeText(p), p ? wayTo(p) : '', p?.jack?.room ?? '', p?.jack?.jack ?? '', p?.vlan ? String(p.vlan) : '', time(p?.since), time(p?.seen)]
}

function Frame<T>({ label, rows, columns, rowKey, count, first, csv }: { label: string; rows: T[]; columns: Column<T>[]; rowKey: (row: T) => string; count: string; first?: string; csv: () => string[][] }) {
  const exportCsv = () => saveFile('devices.csv', new Blob([csvTable([first ? [first, ...HEAD] : HEAD, ...csv()])], { type: 'text/csv;charset=utf-8' }))
  return (
    <>
      <div className="min-h-60 flex-1">
        <Table label={label} columns={columns} rows={rows} rowKey={rowKey} />
      </div>
      <div className="flex items-center justify-between gap-3 text-sm text-muted">
        {count}
        <Button size="sm" onClick={exportCsv}>
          Export CSV
        </Button>
      </div>
    </>
  )
}
