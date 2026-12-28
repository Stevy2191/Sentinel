import { useState } from 'react'
import { LevelsField } from '../inventory/LevelsField'
import type { Levels } from '../inventory/settings'
import { Button, Checkbox, Modal, TextInput } from '../ui'
import type { CustomCheck, Means } from './checks'

const MEANS: Array<{ value: Means; label: string }> = [
  { value: 'ok', label: 'Fine' },
  { value: 'warning', label: 'Warning' },
  { value: 'critical', label: 'Critical' },
  { value: 'unknown', label: 'Unknown' },
  { value: 'skip', label: 'Nothing there' },
]

interface CheckDialogProps {
  check: CustomCheck
  /** A number can have limits; words and texts cannot. */
  number: boolean
  onSave: (check: CustomCheck) => void
  onClose: () => void
}

/** What a check is called and when it is a problem. */
export function CheckDialog({ check, number, onSave, onClose }: CheckDialogProps) {
  const [name, setName] = useState(check.name)
  const [levels, setLevels] = useState(check.thresholds ? JSON.stringify(check.thresholds) : '')
  const [states, setStates] = useState(check.states)
  const [usual, setUsual] = useState(check.usual)
  const open = states.some((s) => s.state === null)
  const save = () => {
    const parsed = (levels ? JSON.parse(levels) : {}) as Levels
    onSave({ ...check, name: name.trim(), states, usual, thresholds: parsed.high || parsed.low ? parsed : null })
  }
  return (
    <Modal
      open
      onClose={onClose}
      title={check.symbol}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={name.trim() === '' || open} onClick={save}>
            Done
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <TextInput label="Name" value={name} onChange={(e) => setName(e.target.value)} help={check.name.includes('{label}') ? '{label} stands for the name of each row.' : undefined} />
        {number && <LevelsField def={{ key: check.oid, name: 'Alert when', about: '', kind: 'levels', unit: check.unit === 'C' ? '°C' : check.unit, side: 'both' }} value={levels} onChange={setLevels} />}
        {!number && check.unit === '' && <Checkbox label="Warn when it changes" help="It should stay as it is at the first check." checked={usual} onChange={(e) => {
              setUsual(e.target.checked)
              // A word that only has to stay as it is needs no meaning.
              if (e.target.checked) setStates(states.map((s) => ({ ...s, state: s.state ?? 'ok' })))
            }} />}
        {states.length > 0 && (
          <fieldset>
            <legend className="mb-2 text-sm font-medium">What each word means</legend>
            <ul className="max-h-72 space-y-2 overflow-y-auto pr-1 text-sm">
              {states.map((s) => (
                <li key={s.value} className="grid grid-cols-[minmax(0,1fr)_10rem] items-center gap-3">
                  <span className="[overflow-wrap:anywhere]">
                    {s.word} <span className="text-muted">{s.value}</span>
                  </span>
                  <select
                    aria-label={s.word}
                    value={s.state ?? ''}
                    aria-invalid={s.state === null || undefined}
                    onChange={(e) => setStates(states.map((o) => (o.value === s.value ? { ...o, state: e.target.value as Means } : o)))}
                    className="h-9 rounded-md border border-line bg-bg px-2 aria-[invalid=true]:border-warn"
                  >
                    {s.state === null && <option value="">Choose…</option>}
                    {MEANS.map((m) => (
                      <option key={m.value} value={m.value}>
                        {m.label}
                      </option>
                    ))}
                  </select>
                </li>
              ))}
            </ul>
          </fieldset>
        )}
      </div>
    </Modal>
  )
}
