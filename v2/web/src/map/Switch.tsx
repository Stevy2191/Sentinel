import { cx } from '../ui'
import { SHOWS, type Shows } from './sites'

const NAMES: Record<Shows, string> = { sites: 'Sites', devices: 'Devices', links: 'Links between sites' }

/** What a map of several sites shows. */
export function Switch({ value, onChange }: { value: Shows; onChange: (next: Shows) => void }) {
  return (
    <div role="group" aria-label="Show" className="flex h-10 items-center rounded-md border border-line p-0.5">
      {SHOWS.map((s) => (
        <button key={s} type="button" aria-pressed={s === value} className={cx('h-full whitespace-nowrap rounded px-3', s === value ? 'bg-raised text-fg' : 'text-muted hover:text-fg')} onClick={() => onChange(s)}>
          {NAMES[s]}
        </button>
      ))}
    </div>
  )
}
