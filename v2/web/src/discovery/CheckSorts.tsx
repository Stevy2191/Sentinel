import type { CheckSort } from './check-sorts'

/** One checkbox for each sort of check, for many devices at once. */
export function CheckSorts({ sorts, of, onChange }: { sorts: CheckSort[]; of: number; onChange: (key: string, on: boolean) => void }) {
  return (
    <div className="grid gap-x-4 gap-y-2 sm:grid-cols-2 xl:grid-cols-3">
      {sorts.map((c) => (
        <label key={c.key} className="flex items-start gap-2.5 text-sm">
          <input
            type="checkbox"
            className="mt-0.5 h-4 w-4 accent-brand"
            checked={c.on === c.hosts}
            ref={(el) => {
              if (el) el.indeterminate = c.on > 0 && c.on < c.hosts
            }}
            onChange={(e) => onChange(c.key, e.target.checked)}
          />
          <span>
            {c.title}
            {c.hosts < of && <span className="text-muted"> on {c.hosts}</span>}
          </span>
        </label>
      ))}
    </div>
  )
}
