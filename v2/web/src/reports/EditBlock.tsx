import { cx } from '../ui'
import { EditText } from './EditText'
import { PaperBlock } from './PaperBlock'
import { COLUMN_HEAD, figureGrid, TONES } from './paper-look'
import type { Block, Part } from './types'

interface EditBlockProps {
  block: Block
  part: Part
  /** What names its rows, those that are shown, in their order. */
  keys: string[]
  /** Other words in one place: a row, and a column in it. */
  onWords: (row: string, column: string, text: string) => void
  onPart: (to: Partial<Part>) => void
}

/** A part of a draft on the sheet: every text in it can be typed over, rows
 * can go, and new ones come. */
export function EditBlock({ block: b, part, keys, onWords, onPart }: EditBlockProps) {
  const added = part.added ?? []
  const notes = part.notes ?? []
  const own = (n: number) => n - keys.length
  const isNote = (key: string | undefined) => part.kind === 'timeline' && /^n\d+$/.test(key ?? '')
  const noteAt = (key: string) => Number(key.slice(1))
  const change = (n: number, column: string, text: string) => {
    const key = keys[n]
    if (key === undefined) onPart({ added: added.map((r, i) => (i === own(n) ? Object.assign([...r], { [Number(column)]: text }) : r)) })
    else if (isNote(key) && column === '1') onPart({ notes: text.trim() ? notes.map((x, i) => (i === noteAt(key) ? { ...x, text } : x)) : notes.filter((_, i) => i !== noteAt(key)) })
    else onWords(key, column, text)
  }
  const remove = (n: number) => {
    const key = keys[n]
    if (key === undefined) onPart({ added: added.filter((_, i) => i !== own(n)) })
    else if (isNote(key)) onPart({ notes: notes.filter((_, i) => i !== noteAt(key)) })
    else onPart({ without: [...(part.without ?? []), key] })
  }
  const add = (row: string[]) => onPart({ added: [...added, row] })
  // What was just taken out is gone before the server says so.
  const gone = (n: number) => (keys[n] !== undefined ? part.without?.includes(keys[n]) : own(n) >= added.length)

  switch (b.type) {
    case 'figures':
      return (
        <div className="space-y-2">
          <ul className={figureGrid(b.items.length)}>
            {b.items.map((f, n) =>
              gone(n) ? null : (
                <li key={keys[n] ?? `a${own(n)}`} className="group relative rounded bg-paper-pale px-2 py-2">
                  <EditText label={`Label of figure ${n + 1}`} value={f.label} onSave={(t) => change(n, '0', t)} className="pr-5 text-xs text-paper-quiet" placeholder="Label" />
                  <EditText label={f.label || `Figure ${n + 1}`} value={f.value} onSave={(t) => change(n, '1', t)} className="text-xl font-semibold" placeholder="Value" />
                  <EditText label={`Note of ${f.label || `figure ${n + 1}`}`} value={f.note ?? ''} onSave={(t) => change(n, '2', t)} className="text-xs text-paper-quiet" placeholder="Note" />
                  <Remove what={f.label || `figure ${n + 1}`} onClick={() => remove(n)} className="absolute right-1 top-1" />
                </li>
              ),
            )}
          </ul>
          <AddButton onClick={() => add(['', '', ''])}>Add a figure</AddButton>
        </div>
      )
    case 'table': {
      const shares = b.columns.reduce((n, c) => n + (c.share ?? 0), 0)
      return (
        <div className="space-y-2">
          <div className="overflow-x-auto">
            <table className="w-full text-[13px]">
              <thead>
                <tr className="border-b border-paper-ink text-left text-xs text-paper-quiet">
                  {b.columns.map((c, n) => (
                    <th key={n} scope="col" style={c.share ? { width: `${(c.share / shares) * 100}%` } : undefined} className={cx(COLUMN_HEAD, c.right && 'text-right')}>
                      {c.title}
                    </th>
                  ))}
                  <th>
                    <span className="sr-only">Remove</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {b.rows.map((r, n) =>
                  gone(n) ? null : (
                    <tr key={keys[n] ?? `a${own(n)}`} className="group border-b border-paper-hair align-top">
                      {r.map((c, i) => {
                        const place = `${b.columns[i]?.title}, row ${n + 1}`
                        // The time of an entry of one's own also puts it in order.
                        if (isNote(keys[n]) && i !== 1)
                          return (
                            <td key={i} className="whitespace-nowrap px-2 py-1.5 first:pl-0">
                              {c.text}
                            </td>
                          )
                        return (
                          <td key={i} className={cx('px-2 py-1 first:pl-0', b.columns[i]?.right && 'text-right tabular-nums')}>
                            <EditText label={place} tight={!b.columns[i]?.share} value={c.text} onSave={(t) => change(n, String(i), t)} className={cx('-mx-1', c.tone && TONES[c.tone])} placeholder="…" />
                            {c.note && <EditText label={`${place}, small line`} value={c.note} onSave={(t) => change(n, `${i}n`, t)} className="-mx-1 text-xs text-paper-quiet" />}
                          </td>
                        )
                      })}
                      <td className="w-6 py-1">
                        <Remove what={`row ${n + 1}`} onClick={() => remove(n)} />
                      </td>
                    </tr>
                  ),
                )}
              </tbody>
            </table>
          </div>
          {/* An entry of a timeline needs its time: that is in the list beside the sheet. */}
          {part.kind !== 'timeline' && <AddButton onClick={() => add(b.columns.map(() => ''))}>Add a row</AddButton>}
        </div>
      )
    }
    case 'line':
      return (
        <div>
          <PaperBlock block={{ ...b, label: '' }} />
          <EditText label="Words below the chart" value={b.label} onSave={(t) => onWords('label', '0', t)} className="-mx-1 mt-1.5 text-xs text-paper-quiet" />
        </div>
      )
    case 'nothing':
      return (
        <div className="space-y-1">
          <PaperBlock block={b} />
          {part.kind === 'told' && <AddButton onClick={() => add([''])}>Add a row</AddButton>}
        </div>
      )
    default:
      return <PaperBlock block={b} />
  }
}

function Remove({ what, onClick, className }: { what: string; onClick: () => void; className?: string }) {
  return (
    <button type="button" aria-label={`Remove ${what}`} title="Remove" onClick={onClick} className={cx('h-6 w-6 shrink-0 rounded text-paper-quiet hover:bg-paper-pale hover:text-paper-bad md:opacity-0 md:focus-visible:opacity-100 md:group-focus-within:opacity-100 md:group-hover:opacity-100', className)}>
      <span aria-hidden>✕</span>
    </button>
  )
}

function AddButton({ onClick, children }: { onClick: () => void; children: string }) {
  return (
    <button type="button" onClick={onClick} className="rounded px-1 py-0.5 text-xs font-medium text-paper-accent hover:underline">
      + {children}
    </button>
  )
}
