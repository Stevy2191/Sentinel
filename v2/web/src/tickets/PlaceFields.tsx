import type { Choice, Place } from './desk'
import { useDeskList } from './desk'

const CONTROL = 'h-10 min-w-0 rounded-md border border-line bg-bg px-3 text-sm'

interface Props {
  value: Place
  onChange: (value: Place) => void
}

/** Where a ticket goes: department, person and category. */
export function PlaceFields({ value: p, onChange }: Props) {
  const departments = useDeskList('departments')
  const people = useDeskList(`departments/${p.department.id}/people`, p.department.id !== '')
  const failed = departments.error ?? people.error
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-2">
      <Pick label="Department" none="Choose a department" required value={p.department.id ? p.department : null} rows={departments.data} onChange={(department) => onChange({ ...p, department: department ?? { id: '', name: '' }, assignee: null })} />
      <Pick label="Person" none="Nobody yet" value={p.assignee} rows={people.data} onChange={(assignee) => onChange({ ...p, assignee })} />
      <input aria-label="Category" placeholder="Category" maxLength={100} value={p.category ?? ''} onChange={(e) => onChange({ ...p, category: e.target.value || null })} className={`${CONTROL} w-36`} />
      {failed && (
        <span role="alert" className="text-crit">
          {failed.message}
        </span>
      )}
    </span>
  )
}

interface PickProps {
  label: string
  none: string
  required?: boolean
  value: Choice | null
  rows: Choice[] | undefined
  onChange: (value: Choice | null) => void
}

/** What is chosen stays in the list, also when the desk cannot be asked. */
function Pick({ label, none, required, value, rows = [], onChange }: PickProps) {
  const all = value && !rows.some((r) => r.id === value.id) ? [value, ...rows] : rows
  return (
    <select aria-label={label} required={required} value={value?.id ?? ''} onChange={(e) => onChange(all.find((r) => r.id === e.target.value) ?? null)} className={`${CONTROL} max-w-56`}>
      <option value="">{none}</option>
      {all.map((r) => (
        <option key={r.id} value={r.id}>
          {r.name || r.id}
        </option>
      ))}
    </select>
  )
}
