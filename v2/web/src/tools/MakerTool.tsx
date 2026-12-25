import { useState, type FormEvent } from 'react'
import { Link } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'
import { Button, Card, Field, Table, type Column } from '../ui'
import { useMakers, type Maker } from './tools'

const COLUMNS: Column<Maker & { n: number }>[] = [
  { key: 'mac', header: 'MAC address', render: (m) => <span className="break-all font-mono text-[13px]">{m.mac ?? m.asked}</span> },
  { key: 'maker', header: 'Maker', render: (m) => m.maker ?? <span className="text-muted">{m.mac === null ? 'Not a MAC address' : m.group ? 'For many devices at once' : m.made_up ? 'Hidden by the device' : 'Not on the list'}</span> },
  {
    key: 'find',
    header: 'On the network',
    render: (m) =>
      m.mac?.length === 17 && !m.group ? (
        <Link to={`/tools/find?${new URLSearchParams({ q: m.mac })}`} className="text-brand hover:underline">
          Find it
        </Link>
      ) : (
        '—'
      ),
  },
]

/** Who made devices, by the first half of their MAC addresses. */
export function MakerTool() {
  const [text, setText] = useState('')
  const [q, setQ] = useState('')
  const makers = useMakers(q)
  const look = (e: FormEvent) => {
    e.preventDefault()
    setQ(text.trim().split(/[\s,;]+/).slice(0, 200).join(' '))
  }
  return (
    <>
      <Card title="MAC address maker" detail="From the list of the IEEE that is a part of Sentinel">
        <form onSubmit={look} className="grid justify-items-start gap-3">
          <div className="w-full">
            <Field label="MAC addresses" help="In any form, also only the first 6 characters; up to 200">
              {({ id, describedBy }) => <textarea id={id} aria-describedby={describedBy} autoFocus rows={3} spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} className="w-full rounded-md border border-line bg-bg px-3 py-2 font-mono text-sm text-fg" />}
            </Field>
          </div>
          <Button type="submit" variant="primary" busy={makers.isFetching}>
            Look up
          </Button>
        </form>
      </Card>
      {makers.isError && <ErrorState error={makers.error} what="the makers" onRetry={() => void makers.refetch()} />}
      {makers.data && (
        <div className="min-h-60 flex-1">
          <Table label="Makers" columns={COLUMNS} rows={makers.data.map((m, n) => ({ ...m, n }))} rowKey={(m) => String(m.n)} />
        </div>
      )}
    </>
  )
}
