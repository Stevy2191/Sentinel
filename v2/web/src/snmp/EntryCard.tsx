import type { MibEntry } from './mibs'

const KIND: Record<MibEntry['kind'], string> = { folder: 'Folder', value: 'Value', table: 'Table', row: 'Row of a table', column: 'Column of a table', trap: 'Trap' }

/** What the MIB says about a place in the tree. */
export function EntryCard({ entry }: { entry: MibEntry }) {
  const type = [KIND[entry.kind], entry.type_name || entry.base, entry.units, entry.readable && (entry.writable ? 'a setting of the device' : 'read-only')].filter(Boolean).join(', ')
  const rows: Array<[string, string]> = [
    ['OID', entry.oid],
    ['Module', entry.module ?? ''],
    ['Type', type],
    ['Words', entry.words.map((w) => `${w.word} (${w.value})`).join(', ')],
    ['Rows by', entry.index.join(', ')],
    ['Description', entry.description],
  ]
  return (
    <section aria-label={entry.name || entry.oid} className="min-w-0 rounded-xl border border-line bg-surface p-5">
      <h2 className="mb-3 font-semibold [overflow-wrap:anywhere]">{entry.name || entry.oid}</h2>
      <dl className="grid md:max-h-72 grid-cols-[7rem_minmax(0,1fr)] gap-x-4 gap-y-2 overflow-y-auto text-sm">
        {rows
          .filter(([, text]) => text)
          .map(([name, text]) => (
            <div key={name} className="contents">
              <dt className="text-muted">{name}</dt>
              <dd className={name === 'OID' ? 'font-mono [overflow-wrap:anywhere]' : 'whitespace-pre-line [overflow-wrap:anywhere]'}>{text}</dd>
            </div>
          ))}
      </dl>
    </section>
  )
}
