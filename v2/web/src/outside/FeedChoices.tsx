import { useState } from 'react'
import { Checkbox, Select, TextInput } from '../ui'
import { notListed, partsFor, wordsOf, type Counts, type Edition, type FoundFeed } from './outside'

/** What counts of all that a status page tells: parts, or words in its notices,
 * and for Webex the edition and regions. `everyEdition`: offers all of them too. */
export function FeedChoices({ found, value, onChange, everyEdition = false }: { found: FoundFeed; value: Counts; onChange: (v: Counts) => void; everyEdition?: boolean }) {
  const [words, setWords] = useState(value.parts.join(', '))
  const parts = partsFor(found, value.edition)
  return (
    <>
      {found.parts.some((p) => p.edition) && (
        <Select
          label="Edition"
          value={value.edition ?? ''}
          onChange={(e) => onChange({ ...value, edition: (e.target.value || null) as Edition | null, parts: [] })}
          options={[...(everyEdition ? [{ value: '', label: 'All' }] : []), { value: 'commercial', label: 'Commercial' }, { value: 'government', label: 'Government (FedRAMP)' }]}
        />
      )}
      {(found.parts.length > 1 || (found.parts.length === 1 && value.parts.length > 0)) && <Parts key={value.edition} all={parts} picked={value.parts} onChange={(p) => onChange({ ...value, parts: p })} />}
      {found.regions.length > 0 && (
        <fieldset className="space-y-2">
          <legend className="text-sm font-medium">Regions you use{value.regions.length === 0 ? ' (all count)' : ` (${value.regions.length})`}</legend>
          <div className="grid gap-1.5 sm:grid-cols-2">
            {[...value.regions.filter((r) => !found.regions.includes(r)), ...found.regions].map((r) => (
              <Checkbox key={r} label={r} checked={value.regions.includes(r)} onChange={(e) => onChange({ ...value, regions: e.target.checked ? [...value.regions, r] : value.regions.filter((x) => x !== r) })} />
            ))}
          </div>
        </fieldset>
      )}
      {found.parts.length === 0 && (
        <TextInput
          label="Only notices with these words"
          placeholder="All notices"
          value={words}
          onChange={(e) => {
            setWords(e.target.value)
            onChange({ ...value, parts: wordsOf(e.target.value) })
          }}
          help="Such as a region or a product, with commas between them."
        />
      )}
    </>
  )
}

/** The parts that count. */
function Parts({ all, picked, onChange }: { all: FoundFeed['parts']; picked: string[]; onChange: (p: string[]) => void }) {
  const [text, setText] = useState('')
  // What was chosen stays in view once taken away, to put it back.
  const [before] = useState(picked)
  // Not on the page like this. Some still count: names from before the group was
  // part of them.
  const kept = before.filter((n) => !all.some((p) => p.name === n))
  const gone = notListed(all, kept)
  const search = text.trim().toLowerCase()
  // Whole products first; what is in them only when someone looks for it.
  const products = all.some((p) => p.product)
  const shown = all.filter((p) => picked.includes(p.name) || before.includes(p.name) || (search ? p.name.toLowerCase().includes(search) : !products || p.product))
  const names = [...new Set(shown.map((p) => p.name))]
  const box = (n: string, label = n) => <Checkbox key={n} label={label} checked={picked.includes(n)} onChange={(e) => onChange(e.target.checked ? [...picked, n] : picked.filter((x) => x !== n))} />
  return (
    <fieldset className="space-y-2">
      <legend className="text-sm font-medium">Parts you use{picked.length === 0 ? ' (all count)' : ` (${picked.length})`}</legend>
      {(all.length > 8 || products) && <input type="search" aria-label="Find a part" placeholder="Find a part" value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()} className="h-9 w-full rounded-md border border-line bg-bg px-3 text-sm" />}
      <div className="max-h-40 space-y-1.5 overflow-y-auto rounded-md border border-line px-3 py-2">
        {kept.map((n) => box(n, gone.includes(n) ? `${n} (no longer on their page)` : n))}
        {names.length === 0 && <p className="text-sm text-muted">Nothing found.</p>}
        {names.map((n) => box(n))}
      </div>
      {products && <p className="text-xs text-muted">Each one counts with all that is in it. Search to choose only a part of one.</p>}
    </fieldset>
  )
}
