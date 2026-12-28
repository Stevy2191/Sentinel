import { ms } from './tools'

const HEIGHT = 120

/** One bar for each ping; what did not come back has a cross instead. */
export function PingBars({ answers, asked }: { answers: Array<{ n: number; ms: number | null }>; asked: number }) {
  const worst = Math.max(0, ...answers.map((a) => a.ms ?? 0))
  const top = worst > 0 ? worst : 1
  return (
    <figure>
      <div role="img" aria-label={`Each ping, up to ${ms(worst)}`} className="flex items-end gap-0.5 border-b border-line" style={{ height: HEIGHT }}>
        {Array.from({ length: asked }, (_, i) => {
          const a = answers.find((x) => x.n === i + 1)
          const title = a && `${a.n}: ${a.ms === null ? 'no answer' : ms(a.ms)}`
          return (
            <div key={i} title={title} className="flex h-full min-w-0 max-w-12 flex-1 items-end justify-center">
              {a && (a.ms === null ? <span className="text-xs font-bold text-crit">✕</span> : <div className="w-full rounded-t-sm bg-brand" style={{ height: `${Math.max(2, (100 * a.ms) / top)}%` }} />)}
            </div>
          )
        })}
      </div>
      <figcaption className="mt-1.5 text-xs text-muted">Each ping. The tallest took {ms(worst || null)}.</figcaption>
    </figure>
  )
}
