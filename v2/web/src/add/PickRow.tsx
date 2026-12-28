import type { ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { ServiceFields } from '../service/ServiceFields'
import { kindDef } from '../service/kinds'
import { Checkbox, TextInput } from '../ui'
import { titleOf, type Pick } from './picks'

interface PickRowProps {
  pick: Pick
  onChange: (part: Partial<Pick>) => void
  onRemove: () => void
  error: ApiError | null
}

/** One check to choose, with its settings unfolded below on request. */
export function PickRow({ pick: p, onChange, onRemove, error }: PickRowProps) {
  const def = kindDef(p.kind)
  const title = titleOf(p)
  // A wrong value must not hide.
  const open = p.on && (p.open || !!error)
  return (
    <li className="py-1.5">
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <Checkbox label={title} help={p.about} checked={p.on} onChange={(e) => (p.extra ? onRemove() : onChange({ on: e.target.checked, open: false }))} />
        </div>
        {p.on && (
          <button type="button" className="shrink-0 py-0.5 text-sm text-brand hover:underline" aria-expanded={open} aria-label={`Settings of ${title}`} onClick={() => onChange({ open: !open })}>
            {open ? 'Hide settings' : 'Settings'}
          </button>
        )}
      </div>
      {open && def && (
        <fieldset aria-label={`${title} settings`} className="ml-7 mt-3 space-y-4 rounded-lg border border-line p-4">
          <TextInput label="Name" required maxLength={128} value={p.name} onChange={(e) => onChange({ name: e.target.value })} error={fieldError(error, 'name')} />
          <ServiceFields def={def} value={p.params} onChange={(params) => onChange({ params })} secrets={p.secrets} onSecrets={(secrets) => onChange({ secrets })} error={error} />
        </fieldset>
      )}
    </li>
  )
}
