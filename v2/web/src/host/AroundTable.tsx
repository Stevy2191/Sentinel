import { whatKind } from '../devices/neighbors'
import { Checkbox, cx } from '../ui'
import { Chip } from '../ui/Chip'
import { choose, goesBehind, keyOf, setFirst, sideOf, toggleAdd, type Choice, type Near, type Side } from './around'

const SIDES: Array<{ side: Side; label: string }> = [
  { side: 'through', label: 'Reached through' },
  { side: 'behind', label: 'Behind it' },
  { side: 'neither', label: 'Leave out' },
]

interface AroundTableProps {
  near: Near[]
  choice: Choice
  onChange: (choice: Choice) => void
}

/** The neighbors of a device, and where each is. */
export function AroundTable({ near, choice, onChange }: AroundTableProps) {
  return (
    <div className="space-y-3 text-sm">
      <div className="max-h-96 overflow-auto">
        <table className="w-full" aria-label="How it is connected">
          <thead className="text-left text-muted">
            <tr className="border-b border-line">
              {['Device', 'On port', 'Where it is'].map((h) => (
                <th key={h} className="py-2 pr-4 font-medium">
                  {h}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {near.map((n) => {
              const side = sideOf(n, choice)
              const kind = whatKind(n.kind)
              return (
                <tr key={keyOf(n)} className="border-b border-line/60">
                  <td className="py-2 pr-4">
                    <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                      <span className="break-words font-medium">{n.name}</span>
                      {kind && <span className="text-muted">{kind}</span>}
                      {n.host_id === null && <Chip kind="plain">Not in Sentinel</Chip>}
                    </span>
                  </td>
                  <td className="py-2 pr-4 font-mono text-xs">{n.ports.join(', ') || '—'}</td>
                  <td className="py-2">
                    {n.host_id === null ? (
                      <Checkbox label={goesBehind(n, choice) ? 'Add it too, behind this one' : 'Add it too'} aria-label={`Add ${n.name} too`} checked={choice.add.includes(keyOf(n))} onChange={() => onChange(toggleAdd(choice, n))} />
                    ) : (
                      <div role="group" aria-label={`Where ${n.name} is`} className="inline-flex overflow-hidden rounded-md border border-line">
                        {SIDES.map((s) => (
                          <button
                            key={s.side}
                            type="button"
                            aria-pressed={s.side === side}
                            onClick={() => onChange(choose(choice, n, s.side))}
                            className={cx('h-8 whitespace-nowrap border-l border-line px-3 first:border-l-0', s.side === side ? 'bg-primary font-medium text-on-primary' : 'text-muted hover:bg-raised hover:text-fg')}
                          >
                            {s.side === side && <span aria-hidden>✓ </span>}
                            {s.label}
                          </button>
                        ))}
                      </div>
                    )}
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
      <Checkbox label="This is the first device at its site. Everything here is behind it." checked={choice.first} onChange={(e) => onChange(setFirst(choice, e.target.checked))} />
    </div>
  )
}
