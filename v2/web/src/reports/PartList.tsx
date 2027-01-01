import { useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { Button, Checkbox, cx, Modal, Select, TextInput } from '../ui'
import type { Entry, PartRow } from './api'
import { canAdd, movePart, partKind } from './parts'
import type { Kind, Part } from './types'

interface PartListProps {
  kind: Kind
  parts: Part[]
  chosen: string | null
  onChoose: (id: string | null) => void
  onChange: (parts: Part[]) => void
  /** Of a report about an incident: what its timeline and its chart can have. */
  entries?: Entry[]
  values?: Array<{ id: number; name: string }>
  /** Of a draft: the rows of its parts, and what goes back to Sentinel's own words. */
  rows?: Record<string, PartRow[]>
  onReset?: (part: Part) => void
  /** Whether people changed something in a part. */
  changed?: (part: Part) => boolean
}

/** The parts of a report in their order: drag one by its handle (or use the
 * arrow keys there), turn it off, or open it to change it. */
export function PartList({ kind, parts, chosen, onChoose, onChange, entries, values, rows, onReset, changed }: PartListProps) {
  const list = useRef<HTMLUListElement>(null)
  const [held, setHeld] = useState<string | null>(null)
  const [adding, setAdding] = useState(false)
  const [said, setSaid] = useState('')
  const change = (id: string, to: Partial<Part>) => onChange(parts.map((p) => (p.id === id ? { ...p, ...to } : p)))
  const moveTo = (id: string, to: number) => {
    const from = parts.findIndex((p) => p.id === id)
    if (from < 0 || from === to || to < 0 || to >= parts.length) return
    onChange(movePart(parts, from, to))
    setSaid(`${nameOf(parts[from])}: place ${to + 1} of ${parts.length}`)
  }
  const drag = (id: string) => (e: PointerEvent) => {
    if (held !== id || !list.current) return
    const rows = [...list.current.children]
    const over = rows.findIndex((r) => e.clientY < r.getBoundingClientRect().bottom)
    moveTo(id, over < 0 ? rows.length - 1 : over)
  }
  const keys = (id: string, at: number) => (e: KeyboardEvent) => {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return
    e.preventDefault()
    moveTo(id, at + (e.key === 'ArrowUp' ? -1 : 1))
  }
  return (
    <div className="space-y-3">
      <p aria-live="polite" className="sr-only">
        {said}
      </p>
      <ul ref={list} aria-label="Parts of the report" className={cx('space-y-1', held && 'select-none')}>
        {parts.map((p, at) => (
          <li key={p.id} className={cx('rounded-md', chosen === p.id ? 'bg-raised' : 'hover:bg-raised/60', held === p.id && 'ring-2 ring-brand')}>
            <div className="flex items-center gap-1 py-1 pl-1 pr-2.5">
              <button
                type="button"
                aria-label={`Move ${nameOf(p)}`}
                title="Drag to move, or use the arrow keys"
                className={cx('flex h-8 w-6 shrink-0 touch-none items-center justify-center rounded text-muted hover:text-fg', held === p.id ? 'cursor-grabbing' : 'cursor-grab')}
                onPointerDown={(e) => {
                  if (e.button !== 0) return
                  e.currentTarget.setPointerCapture(e.pointerId)
                  setHeld(p.id)
                }}
                onPointerMove={drag(p.id)}
                onPointerUp={() => setHeld(null)}
                onPointerCancel={() => setHeld(null)}
                onKeyDown={keys(p.id, at)}
              >
                <svg aria-hidden viewBox="0 0 10 16" className="h-4 w-2.5" fill="currentColor">
                  {[2, 8, 14].flatMap((y) => [2, 8].map((x) => <circle key={`${x}${y}`} cx={x} cy={y} r="1.4" />))}
                </svg>
              </button>
              <button type="button" aria-expanded={chosen === p.id} onClick={() => onChoose(chosen === p.id ? null : p.id)} className={cx('min-w-0 flex-1 truncate py-1.5 text-left text-sm font-medium', !p.on && 'text-muted')}>
                {nameOf(p)}
              </button>
              <input type="checkbox" aria-label={`Show ${nameOf(p)}`} checked={p.on} onChange={(e) => change(p.id, { on: e.target.checked })} className="h-4 w-4" />
            </div>
            {chosen === p.id && <PartOptions part={p} entries={entries} values={values} rows={rows?.[p.id]} onChange={(to) => change(p.id, to)} onReset={onReset && changed?.(p) ? () => onReset(p) : undefined} onRemove={() => onChange(parts.filter((x) => x.id !== p.id))} />}
          </li>
        ))}
      </ul>
      {canAdd(kind, parts).length > 0 && (
        <Button size="sm" onClick={() => setAdding(true)}>
          + Add a part
        </Button>
      )}
      {adding && (
        <Modal open onClose={() => setAdding(false)} title="Add a part">
          <ul className="grid gap-1 sm:grid-cols-2">
            {canAdd(kind, parts).map((k) => (
              <li key={k.kind}>
                <button
                  type="button"
                  className="h-full w-full rounded-md px-3 py-2.5 text-left hover:bg-raised"
                  onClick={() => {
                    const id = newId()
                    onChange([...parts, { id, kind: k.kind, title: k.kind === 'text' ? 'Note' : k.name, on: true }])
                    onChoose(id)
                    setAdding(false)
                  }}
                >
                  <span className="block text-sm font-medium">{k.name}</span>
                  <span className="block text-xs text-muted">{k.about}</span>
                </button>
              </li>
            ))}
          </ul>
        </Modal>
      )}
    </div>
  )
}

const nameOf = (p: Part | undefined) => p?.title || partKind(p?.kind ?? '')?.name || ''
/** Never one that was there before: words of a part that is gone are not its own. */
const newId = () => `p${Date.now().toString(36)}`

const ORDERS = [
  { value: 'time', label: 'In the order of time' },
  { value: 'longest', label: 'Longest first' },
  { value: 'severity', label: 'Most serious first' },
]
const SHOWN = [
  { value: 'bars', label: 'Bars' },
  { value: 'columns', label: 'Columns' },
  { value: 'table', label: 'Table' },
]
const PER = [
  { value: 'site', label: 'Site' },
  { value: 'device', label: 'Device' },
]
const MOST = [3, 5, 6, 10, 12, 25, 50]

type Setting = NonNullable<ReturnType<typeof partKind>>['sets'][number]
const sets = (p: Part, what: Setting) => partKind(p.kind)?.sets.includes(what) ?? false

interface PartOptionsProps extends Pick<PartListProps, 'entries' | 'values'> {
  part: Part
  rows?: PartRow[]
  onChange: (to: Partial<Part>) => void
  onReset?: () => void
  onRemove: () => void
}

function PartOptions({ part: p, entries = [], values = [], rows = [], onChange, onReset, onRemove }: PartOptionsProps) {
  const out = sets(p, 'entries') ? [] : rows.filter((r) => p.without?.includes(r.key))
  return (
    <div className="space-y-3 px-3 pb-3 pt-1">
      <TextInput label="Heading" maxLength={100} value={p.title} placeholder="No heading" onChange={(e) => onChange({ title: e.target.value })} />
      {sets(p, 'text') && (
        <label className="block space-y-1.5 text-sm font-medium">
          Text
          <textarea rows={4} maxLength={5000} value={p.text ?? ''} onChange={(e) => onChange({ text: e.target.value })} className="block w-full rounded-md border border-line bg-bg px-3 py-2 font-normal" />
        </label>
      )}
      {sets(p, 'value') && <Select label="Value" value={String(p.value ?? '')} onChange={(e) => onChange({ value: e.target.value ? Number(e.target.value) : undefined })} options={[{ value: '', label: 'The one that shows it best' }, ...values.map((v) => ({ value: String(v.id), label: v.name }))]} />}
      {sets(p, 'entries') && <TimelineEntries part={p} entries={entries} onChange={onChange} />}
      <div className="grid grid-cols-2 gap-3 empty:hidden">
        {sets(p, 'order') && <Select label="Order" value={p.order ?? 'time'} onChange={(e) => onChange({ order: e.target.value as Part['order'] })} options={ORDERS} />}
        {sets(p, 'show') && <Select label="Shown as" value={p.show ?? 'bars'} onChange={(e) => onChange({ show: e.target.value as Part['show'] })} options={SHOWN} />}
        {sets(p, 'per') && <Select label="A row for each" value={p.per ?? 'site'} onChange={(e) => onChange({ per: e.target.value as Part['per'], most: e.target.value === 'device' ? 25 : undefined })} options={PER} />}
        {(sets(p, 'most') || p.per === 'device') && <Select label="At most" value={String(p.most ?? '')} onChange={(e) => onChange({ most: e.target.value ? Number(e.target.value) : undefined })} options={[...MOST.map((n) => ({ value: String(n), label: String(n) })), { value: '', label: 'All' }]} />}
        {sets(p, 'target') && <TextInput label="Goal (%)" type="number" min={0} max={100} step="any" value={p.target ?? ''} placeholder="None" onChange={(e) => onChange({ target: e.target.value === '' ? null : Number(e.target.value) })} />}
      </div>
      <Checkbox label="Begin on a new page" checked={p.new_page ?? false} onChange={(e) => onChange({ new_page: e.target.checked })} />
      {out.length > 0 && (
        <div className="text-sm">
          <h4 className="mb-1 font-medium">Left out</h4>
          <ul className="space-y-1">
            {out.map((r) => (
              <li key={r.key} className="flex items-baseline gap-2">
                <span className="min-w-0 flex-1 break-words text-muted">{r.text}</span>
                <button type="button" aria-label={`Put back ${r.text}`} className="text-brand hover:underline" onClick={() => onChange({ without: p.without?.filter((k) => k !== r.key) })}>
                  Put back
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        {onReset && (
          <Button size="sm" onClick={onReset}>
            Undo all changes here
          </Button>
        )}
        <Button size="sm" onClick={onRemove}>
          Delete this part
        </Button>
      </div>
    </div>
  )
}

/** Which entries of a timeline are in the report, and those that people add. */
function TimelineEntries({ part: p, entries, onChange }: { part: Part; entries: Entry[]; onChange: (to: Partial<Part>) => void }) {
  const [at, setAt] = useState('')
  const [text, setText] = useState('')
  const out = p.without ?? []
  const notes = p.notes ?? []
  return (
    <div className="space-y-3 text-sm">
      <ul aria-label="Entries" className="max-h-72 space-y-1 overflow-y-auto">
        {entries
          .filter((e) => !e.key.startsWith('n'))
          .map((e) => (
            <li key={e.key}>
              <label className="flex cursor-pointer gap-2 rounded px-1 py-1 hover:bg-bg/60">
                <input type="checkbox" checked={!out.includes(e.key)} onChange={(x) => onChange({ without: x.target.checked ? out.filter((k) => k !== e.key) : [...out, e.key] })} className="mt-0.5 h-4 w-4 shrink-0" />
                <span className="min-w-0 break-words">
                  <span className="text-muted">{e.time}</span> {e.text}
                </span>
              </label>
            </li>
          ))}
        {notes.map((n, i) => (
          <li key={`${n.at} ${n.text}`} className="flex gap-2 px-1 py-1">
            <button type="button" aria-label={`Remove ${n.text}`} onClick={() => onChange({ notes: notes.filter((_, x) => x !== i) })} className="h-5 w-4 shrink-0 text-muted hover:text-fg">
              <span aria-hidden>✕</span>
            </button>
            <span className="min-w-0 break-words">
              <span className="text-muted">{entries.find((e) => e.key === `n${i}`)?.time}</span> {n.text}
            </span>
          </li>
        ))}
      </ul>
      <fieldset className="space-y-2">
        <legend className="mb-1.5 font-medium">Add an entry</legend>
        <TextInput label="When" type="datetime-local" value={at} onChange={(e) => setAt(e.target.value)} />
        <TextInput label="What happened" maxLength={500} value={text} onChange={(e) => setText(e.target.value)} />
        <Button
          size="sm"
          disabled={!at || !text.trim()}
          onClick={() => {
            onChange({ notes: [...notes, { at, text: text.trim() }] })
            setText('')
          }}
        >
          Add
        </Button>
      </fieldset>
    </div>
  )
}
