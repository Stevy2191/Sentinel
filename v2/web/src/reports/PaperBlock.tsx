import { cx } from '../ui'
import { COLUMN_HEAD, figureGrid, TONES } from './paper-look'
import type { Block } from './types'

/** What people wrote: paragraphs, and lines with "- " as a list. */
export function Words({ text }: { text: string }) {
  const parts: Array<string | string[]> = []
  for (const line of text.split('\n')) {
    const last = parts.at(-1)
    if (line.startsWith('- ')) {
      if (Array.isArray(last)) last.push(line.slice(2))
      else parts.push([line.slice(2)])
    } else if (line.trim()) parts.push(line)
  }
  return (
    <div className="space-y-2 break-words leading-relaxed">
      {parts.map((p, n) =>
        Array.isArray(p) ? (
          <ul key={n} className="list-disc space-y-1 pl-4 marker:text-paper-accent">
            {p.map((l, i) => (
              <li key={i}>{l}</li>
            ))}
          </ul>
        ) : (
          <p key={n}>{p}</p>
        ),
      )}
    </div>
  )
}

/** One thing in a report, drawn as `report.typ` draws it in the PDF. */
export function PaperBlock({ block: b }: { block: Block }) {
  switch (b.type) {
    case 'words':
      return <Words text={b.text} />
    case 'nothing':
      return <p className="text-paper-quiet">{b.text}</p>
    case 'figures':
      return (
        <dl className={figureGrid(b.items.length)}>
          {b.items.map((f, n) => (
            <div key={n} className="rounded bg-paper-pale px-3 py-2.5">
              <dt className="text-xs text-paper-quiet">{f.label}</dt>
              <dd className="mt-1 text-xl font-semibold">{f.value}</dd>
              {f.note && <dd className="mt-0.5 text-xs text-paper-quiet">{f.note}</dd>}
            </div>
          ))}
        </dl>
      )
    case 'table': {
      const shares = b.columns.reduce((n, c) => n + (c.share ?? 0), 0)
      return (
        <div className="overflow-x-auto">
          <table className="w-full text-[13px]">
            <thead>
              <tr className="border-b border-paper-ink text-left text-xs text-paper-quiet">
                {b.columns.map((c, n) => (
                  <th key={n} scope="col" style={c.share ? { width: `${(c.share / shares) * 100}%` } : undefined} className={cx(COLUMN_HEAD, c.right && 'text-right')}>
                    {c.title}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {b.rows.map((r, n) => (
                <tr key={n} className="border-b border-paper-hair align-top">
                  {r.map((c, i) => (
                    <td key={i} className={cx('px-2 py-1.5 first:pl-0 last:pr-0', b.columns[i]?.share ? 'break-words' : 'whitespace-nowrap', b.columns[i]?.right && 'text-right tabular-nums')}>
                      <span className={c.tone && TONES[c.tone]}>{c.text}</span>
                      {c.note && <span className="block text-xs text-paper-quiet">{c.note}</span>}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )
    }
    case 'bars': {
      const most = Math.max(...b.items.map((i) => i.value), 0.0001)
      return (
        <dl className="grid grid-cols-[auto_1fr_auto] items-center gap-x-3 gap-y-2 text-[13px]">
          {b.items.map((i, n) => (
            <div key={n} className="contents">
              <dt>{i.label}</dt>
              <dd aria-hidden className="h-3 rounded-sm bg-paper-pale">
                {i.value > 0 && <div className="h-full rounded-sm bg-paper-accent" style={{ width: `${Math.max(1.2, (i.value / most) * 100)}%` }} />}
              </dd>
              <dd className="text-right font-medium tabular-nums">{i.shown}</dd>
            </div>
          ))}
        </dl>
      )
    }
    case 'columns': {
      const most = Math.max(...b.items.map((i) => i.value), 0.0001)
      return (
        <dl className="flex items-end gap-2 text-xs">
          {b.items.map((i, n) => (
            <div key={n} className="flex min-w-0 flex-1 flex-col-reverse items-center gap-1.5">
              <dt className="text-paper-quiet">{i.label}</dt>
              <dd className="flex w-full flex-col items-center gap-1 font-medium">
                {i.shown}
                <span aria-hidden className={cx('w-3/5 rounded-t-sm bg-paper-accent', n < b.items.length - 1 && 'opacity-45')} style={{ height: Math.max(1, (i.value / most) * 90) }} />
              </dd>
            </div>
          ))}
        </dl>
      )
    }
    case 'days':
      return (
        <div className="grid grid-cols-[auto_1fr_auto] items-center gap-x-4 gap-y-2 text-[13px]">
          {b.items.map((i, n) => (
            <div key={n} className="contents">
              <span>{i.label}</span>
              <span aria-hidden className="flex h-4 items-end gap-0.5">
                {[...i.days].map((d, k) => (
                  <span key={k} className={cx('flex-1 rounded-[1px]', d === 'u' ? 'h-1 bg-paper-accent opacity-40' : d === 's' ? 'h-2.5 bg-paper-short' : d === 'd' ? 'h-4 bg-paper-bad' : 'h-px bg-paper-hair')} />
                ))}
              </span>
              <span className={cx('text-right font-medium tabular-nums', i.missed && 'text-paper-bad')}>{i.shown}</span>
            </div>
          ))}
          <span className="col-start-2 flex justify-between text-xs text-paper-quiet">
            <span>{b.from}</span>
            <span>{b.to}</span>
          </span>
        </div>
      )
    case 'line': {
      const low = b.low ?? 0
      const up = (v: number) => 100 - Math.min(Math.max((v - low) / (b.top - low), 0), 1) * 100
      const limits = b.limits ?? []
      const runs: string[][] = [[]]
      for (const [x, y] of b.points) {
        if (y === null) runs.push([])
        else runs.at(-1)?.push(`${x * 1000},${up(y)}`)
      }
      return (
        <figure>
          <div className="flex gap-2 text-xs text-paper-quiet">
            <div className="flex h-32 w-12 shrink-0 flex-col justify-between text-right leading-none">
              <span>{b.top_text}</span>
              <span>{b.low_text ?? '0'}</span>
            </div>
            <div className="relative min-w-0 flex-1">
              <svg viewBox="0 0 1000 100" preserveAspectRatio="none" className="h-32 w-full" aria-hidden>
                <rect x={b.trouble[0] * 1000} width={Math.max(4, (b.trouble[1] - b.trouble[0]) * 1000)} height={100} className="fill-paper-bad/15" />
                {[0, 50, 100].map((y) => (
                  <line key={y} x2={1000} y1={y} y2={y} className="stroke-paper-hair" vectorEffect="non-scaling-stroke" />
                ))}
                {limits.map((l) => (
                  <line key={l.at} x2={1000} y1={up(l.at)} y2={up(l.at)} strokeWidth={1.25} strokeDasharray="5 4" className="stroke-paper-bad" vectorEffect="non-scaling-stroke" />
                ))}
                {runs.map((r, n) => (
                  <polyline key={n} points={r.join(' ')} fill="none" strokeWidth={1.75} className="stroke-paper-accent" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
                ))}
              </svg>
              {limits.map((l, n) => (
                // Above its line, or below it at the top of the chart; 8rem is the height of the chart.
                // A second one stands at the other end: two can be close together.
                <span key={l.at} className={cx('absolute bg-paper px-0.5 leading-none text-paper-bad', n ? 'right-1' : 'left-1')} style={{ top: `calc(${up(l.at) / 100} * 8rem ${up(l.at) < 14 ? '+ 0.25rem' : '- 0.95rem'})` }}>
                  Limit {l.text}
                </span>
              ))}
              <div className="relative mt-1.5 h-4">
                {b.ticks.map(([at, text]) => (
                  <span key={at} className="absolute whitespace-nowrap" style={{ left: `${at * 100}%`, transform: `translateX(-${at * 100}%)` }}>
                    {text}
                  </span>
                ))}
              </div>
            </div>
          </div>
          {b.label && <figcaption className="mt-1.5 text-xs text-paper-quiet">{b.label}</figcaption>}
        </figure>
      )
    }
  }
}
