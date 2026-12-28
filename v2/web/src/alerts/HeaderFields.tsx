import { useRef } from 'react'
import { Button } from '../ui'
import type { HeaderDraft } from './channels'

const INPUT = 'h-10 min-w-0 rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted/70'

interface Props {
  headers: HeaderDraft[]
  /** As they were saved: a new name needs a new value. */
  saved: HeaderDraft[]
  onChange: (headers: HeaderDraft[]) => void
  error?: string
}

/** Extra HTTP headers. Their values are secrets. */
export function HeaderFields({ headers, saved, onChange, error }: Props) {
  const next = useRef(1000)
  return (
    <fieldset className="space-y-2">
      <legend className="mb-1.5 text-sm font-medium">Headers</legend>
      {headers.map((h, i) => {
        const change = (part: Partial<HeaderDraft>) => onChange(headers.map((x) => (x.key === h.key ? { ...x, ...part } : x)))
        return (
          <div key={h.key} className="flex gap-2">
            <input aria-label={`Header ${i + 1}`} placeholder="Name" required maxLength={200} value={h.name} onChange={(e) => change({ name: e.target.value, saved: h.saved && e.target.value.toLowerCase() === saved.find((x) => x.key === h.key)?.name.toLowerCase() })} className={`${INPUT} w-2/5`} />
            <input aria-label={`Value of header ${i + 1}`} placeholder={h.saved ? 'Saved, hidden' : 'Value'} autoComplete="off" required={!h.saved} maxLength={4000} value={h.value} onChange={(e) => change({ value: e.target.value })} className={`${INPUT} flex-1`} />
            <button type="button" aria-label={`Remove header ${i + 1}`} title="Remove" onClick={() => onChange(headers.filter((x) => x.key !== h.key))} className="rounded px-2 text-muted hover:bg-raised hover:text-fg">
              <span aria-hidden>✕</span>
            </button>
          </div>
        )
      })}
      <Button size="sm" disabled={headers.length >= 20} onClick={() => onChange([...headers, { key: next.current++, name: '', value: '', saved: false }])}>
        + Header
      </Button>
      {error && (
        <p role="alert" className="text-sm text-crit">
          {error}
        </p>
      )}
    </fieldset>
  )
}
