import { fieldLines, partText, type ConfigChange, type RestorePlan } from './versions'

const MARK = { added: ['+', 'text-ok'], changed: ['~', 'text-warn'], removed: ['−', 'text-crit'] } as const

/** What was or would be added, changed and removed. */
export function Changes({ title, changes }: { title: string; changes: ConfigChange[] }) {
  return (
    <section aria-label={title}>
      <h3 className="mb-2 font-semibold">{title}</h3>
      <ul className="space-y-2">
        {changes.map((c, i) => (
          <li key={i} className="flex gap-2">
            <span aria-hidden className={`w-3 shrink-0 font-mono ${MARK[c.action][1]}`}>
              {MARK[c.action][0]}
            </span>
            <span className="min-w-0 break-words">
              {partText(c)} <span className="text-muted">{c.action}</span>
              {fieldLines(c).map((l) => (
                <span key={l} className="block text-muted">
                  {l}
                </span>
              ))}
            </span>
          </li>
        ))}
      </ul>
    </section>
  )
}

/** What is left out, and why. */
export function Kept({ title, kept }: { title: string; kept: RestorePlan['kept'] }) {
  if (kept.length === 0) return null
  return (
    <section aria-label={title}>
      <h3 className="mb-2 font-semibold">{title}</h3>
      <ul className="space-y-2">
        {kept.map((k) => (
          <li key={`${k.part} ${k.name}`} className="break-words">
            {partText(k)}
            <span className="block text-muted">{k.why}</span>
          </li>
        ))}
      </ul>
    </section>
  )
}
