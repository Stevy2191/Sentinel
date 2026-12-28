import { useState } from 'react'
import { Card, Select, Table, TextInput, type Column } from '../ui'
import { split, subnetOf, type Subnet } from './subnet'

const COLUMNS: Column<Subnet>[] = [
  { key: 'network', header: 'Network', render: (s) => <span className="font-mono text-[13px]">{`${s.network}/${s.bits}`}</span> },
  { key: 'first', header: 'First', render: (s) => <span className="font-mono text-[13px]">{s.first}</span> },
  { key: 'last', header: 'Last', render: (s) => <span className="font-mono text-[13px]">{s.last}</span> },
  { key: 'broadcast', header: 'Broadcast', render: (s) => <span className="font-mono text-[13px]">{s.broadcast ?? '—'}</span> },
]

const count = (n: bigint) => (n < 1n << 53n ? n.toLocaleString('en-US') : `2^${n.toString(2).length - 1}`)

/** What a network is, and the smaller ones in it. */
export function SubnetTool() {
  const [text, setText] = useState('10.20.50.32/22')
  const [bits, setBits] = useState('')
  const subnet = subnetOf(text)
  const widest = subnet?.version === 6 ? 128 : 32
  const into = Number(bits)
  const parts = subnet && into > subnet.bits && into <= widest ? split(subnet, into) : null
  const rows: Array<[string, string | null]> = subnet
    ? [
        ['Network', `${subnet.network}/${subnet.bits}`],
        ['Mask', subnet.mask],
        ['Wildcard', subnet.wildcard],
        ['First address', subnet.first],
        ['Last address', subnet.last],
        ['Broadcast', subnet.broadcast],
        ['For devices', count(subnet.usable)],
        ['What it is', subnet.kind],
      ]
    : []
  return (
    <>
      <Card title="Subnet calculator">
        <div className="flex flex-wrap items-start gap-3">
          <div className="min-w-0 flex-[1_1_18rem]">
            <TextInput label="Network" autoFocus autoComplete="off" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} help="10.20.50.32/22, 10.20.50.32 255.255.252.0, or IPv6" error={subnet || !text.trim() ? undefined : 'That is no address or network.'} />
          </div>
          {subnet && subnet.bits < widest && (
            <div className="w-40">
              <Select label="Split into" options={[{ value: '', label: 'Do not split' }, ...Array.from({ length: Math.min(widest - subnet.bits, 16) }, (_, i) => String(subnet.bits + i + 1)).map((b) => ({ value: b, label: `/${b}` }))]} value={into > subnet.bits ? bits : ''} onChange={(e) => setBits(e.target.value)} />
            </div>
          )}
        </div>
        {subnet && (
          <dl className="mt-5 grid grid-cols-[auto_1fr] gap-x-8 gap-y-2 text-sm sm:grid-cols-[auto_1fr_auto_1fr]">
            {rows
              .filter(([, v]) => v)
              .map(([k, v]) => (
                <div key={k} className="contents">
                  <dt className="text-muted">{k}</dt>
                  <dd className="min-w-0 break-words font-mono text-[13px]">{v}</dd>
                </div>
              ))}
          </dl>
        )}
      </Card>
      {parts && (
        <section aria-label="Parts" className="flex min-h-60 flex-1 flex-col gap-2">
          <div className="min-h-0 flex-1">
            <Table label="Parts" columns={COLUMNS} rows={parts.parts} rowKey={(s) => s.network} />
          </div>
          <p className="text-sm text-muted">{parts.total > BigInt(parts.parts.length) ? `The first ${parts.parts.length} of ${count(parts.total)} networks` : `${count(parts.total)} networks`}</p>
        </section>
      )}
    </>
  )
}
