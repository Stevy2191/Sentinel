import { useState } from 'react'
import { Popover } from '../ui'
import { choices, fieldsText, useDeskFields, withField, type FieldValue, type UsedFields } from './desk'

const CONTROL = 'h-10 w-full min-w-0 rounded-md border border-line bg-bg px-3 text-sm'
const OTHER = '\u0000other'

interface Props {
  /** The department whose tickets show what there is to choose. */
  department: string
  value: FieldValue[]
  onChange: (value: FieldValue[]) => void
  /** On the button while nothing is filled in. */
  none: string
}

/** Fields filled in on a ticket, such as its categories. */
export function TicketFields({ department, value, onChange, none }: Props) {
  return (
    <Popover label={<span className="max-w-96 truncate">{fieldsText(value) || none}</span>} title="Ticket fields" align="left">
      {() => <Panel department={department} value={value} onChange={onChange} />}
    </Popover>
  )
}

function Panel({ department, value, onChange }: Omit<Props, 'none'>) {
  const { data, error, isLoading } = useDeskFields(department)
  if (!department) return <p className="text-sm text-muted">Choose a department first.</p>
  if (isLoading) return <p className="text-sm text-muted">Asking Zoho…</p>
  const used: UsedFields = data ?? { fields: [], used: [] }
  // What is filled in stays, also when no ticket has it any more.
  const extra = value.filter((v) => !used.fields.some((f) => f.id === v.id))
  return (
    <div className="space-y-3">
      {error && (
        <p role="alert" className="text-sm text-crit">
          {error.message}
        </p>
      )}
      {[...used.fields, ...extra].map((f) => (
        <OneField key={f.id} id={f.id} name={f.name || f.id} used={used} value={value} onChange={(text) => onChange(withField(value, { id: f.id, name: f.name, value: text }))} />
      ))}
      <p className="text-xs text-muted">These are the fields and values of recent tickets.</p>
    </div>
  )
}

interface OneProps {
  id: string
  name: string
  used: UsedFields
  value: FieldValue[]
  onChange: (text: string) => void
}

function OneField({ id, name, used, value, onChange }: OneProps) {
  const [typing, setTyping] = useState(false)
  const now = value.find((v) => v.id === id)?.value ?? ''
  const { together, others } = choices(used, value, id)
  const options = (all: string[]) =>
    all.map((v) => (
      <option key={v} value={v}>
        {v}
      </option>
    ))
  return (
    <div className="space-y-1">
      <label className="block space-y-1 text-sm">
        <span className="font-medium">{name}</span>
        <select
          aria-label={name}
          value={typing ? OTHER : now}
          onChange={(e) => {
            const other = e.target.value === OTHER
            setTyping(other)
            if (!other) onChange(e.target.value)
          }}
          className={CONTROL}
        >
          <option value="">Not set</option>
          {now && !typing && !together.includes(now) && !others.includes(now) && options([now])}
          {options(together)}
          {others.length > 0 && <optgroup label="Not used with the rest">{options(others)}</optgroup>}
          <option value={OTHER}>Type another…</option>
        </select>
      </label>
      {typing && <input aria-label={`${name}, typed`} placeholder="Exactly as at Zoho" maxLength={100} value={now} onChange={(e) => onChange(e.target.value)} className={CONTROL} />}
    </div>
  )
}
