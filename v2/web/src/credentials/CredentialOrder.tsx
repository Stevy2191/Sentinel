import { Button, Field } from '../ui'
import { MOST_TRIED, kindLabel, useCredentialChoices, type ChosenFor } from './credentials'
import { moved } from '../rules/rules'

interface Props {
  label: string
  help: string
  /** Ids in the order they are tried. */
  value: number[]
  onChange: (value: number[]) => void
  at?: ChosenFor
}

/** The credentials a host tries, in order. Those that may not be used here
 * are grayed out. */
export function CredentialOrder({ label, help, value, onChange, at }: Props) {
  const choices = useCredentialChoices(at)
  const of = (id: number) => choices.data?.find((c) => c.id === id)
  const left = choices.data?.filter((c) => !value.includes(c.id)) ?? []
  const first = choices.isPending ? 'Loading…' : value.length >= MOST_TRIED ? `At most ${MOST_TRIED}` : left.length === 0 ? (value.length === 0 ? 'No credentials yet' : 'No others') : value.length === 0 ? 'Choose one' : 'Add another'
  return (
    <div className="space-y-2">
      <Field label={label} help={help} error={choices.error ? `They could not be loaded: ${choices.error.message}` : undefined}>
        {({ id, describedBy, invalid }) => (
          <select
            id={id}
            value=""
            disabled={left.length === 0 || value.length >= MOST_TRIED}
            aria-invalid={invalid || undefined}
            aria-describedby={describedBy}
            onChange={(e) => onChange([...value, Number(e.target.value)])}
            className="h-10 w-full rounded-md border border-line bg-bg px-3 text-sm text-fg disabled:opacity-50"
          >
            <option value="">{first}</option>
            {left.map((c) => (
              <option key={c.id} value={c.id} disabled={c.allowed === 'no'}>
                {c.name} ({kindLabel(c.kind)}){c.allowed === 'no' ? ': not meant for here' : c.allowed === 'some' ? ': only some hosts here' : ''}
              </option>
            ))}
          </select>
        )}
      </Field>
      {value.length > 0 && (
        <ol aria-label="Tried in this order" className="divide-y divide-line/60 rounded-md border border-line text-sm">
          {value.map((id, i) => {
            const name = of(id)?.name ?? (choices.isPending ? '…' : 'One you cannot see')
            return (
              <li key={id} className="flex items-center gap-1 py-1 pl-3 pr-1">
                <span className="mr-auto min-w-0 break-words">
                  {i + 1}. {name}
                </span>
                {value.length > 1 && (
                  <>
                    <Button size="sm" variant="ghost" aria-label={`Move ${name} up`} disabled={i === 0} onClick={() => onChange(moved(value, id, -1))}>
                      ↑
                    </Button>
                    <Button size="sm" variant="ghost" aria-label={`Move ${name} down`} disabled={i === value.length - 1} onClick={() => onChange(moved(value, id, 1))}>
                      ↓
                    </Button>
                  </>
                )}
                <Button size="sm" variant="ghost" aria-label={`Remove ${name}`} onClick={() => onChange(value.filter((v) => v !== id))}>
                  ✕
                </Button>
              </li>
            )
          })}
        </ol>
      )}
    </div>
  )
}
