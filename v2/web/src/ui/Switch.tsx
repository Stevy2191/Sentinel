import { cx } from './cx'

export interface SwitchProps {
  /** What it turns on, for screen readers. */
  label: string
  on: boolean
  disabled?: boolean
  onChange: (on: boolean) => void
}

/** Turns one thing on or off at once, without a Save button. For a choice in
 * a form, use `Checkbox`. */
export function Switch({ label, on, disabled, onChange }: SwitchProps) {
  return (
    <button type="button" role="switch" aria-checked={on} aria-label={label} disabled={disabled} onClick={() => onChange(!on)} className="inline-flex items-center gap-2.5 rounded disabled:cursor-wait">
      <span aria-hidden className={cx('flex h-5 w-9 shrink-0 items-center rounded-full border px-0.5 transition-colors', on ? 'justify-end border-brand bg-brand' : 'justify-start border-muted bg-raised')}>
        <span className={cx('h-3.5 w-3.5 rounded-full', on ? 'bg-bg' : 'bg-muted')} />
      </span>
      <span aria-hidden className={cx('w-6 text-left', !on && 'text-muted')}>
        {on ? 'On' : 'Off'}
      </span>
    </button>
  )
}
