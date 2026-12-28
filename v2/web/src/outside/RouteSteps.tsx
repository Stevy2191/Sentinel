import { lossText } from '../latency/latency'
import { formatValue } from '../status/graph'
import { cx } from '../ui'
import type { RouteFound } from './route'

const HEAD = 'sticky top-0 border-b border-line bg-raised px-3 py-2 font-medium text-muted first:pl-5 last:pr-5'
const CELL = 'px-3 py-1.5 align-top first:pl-5 last:pr-5'
const time = (v: number | null) => (v === null ? '—' : formatValue(v, 'ms'))

/** The routers on the way, the nearest first. */
export function RouteSteps({ route }: { route: RouteFound }) {
  return (
    <table aria-label="Steps" className="w-full text-sm">
      <thead className="text-left">
        <tr>
          <th scope="col" className={cx(HEAD, 'w-12')}>
            #
          </th>
          <th scope="col" className={HEAD}>
            Who answered
          </th>
          {['Lost', 'Best', 'Typical', 'Worst'].map((h) => (
            <th key={h} scope="col" className={cx(HEAD, 'text-right')}>
              {h}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {route.steps.map((s) => (
          <tr key={s.number} className="border-b border-line/60 last:border-0">
            <td className={cx(CELL, 'tabular-nums text-muted')}>{s.number}</td>
            <td className={CELL}>
              {s.addresses.length === 0 && <span className="text-muted">No answer</span>}
              {s.addresses.map((a, i) => (
                <div key={a} className="break-words">
                  <span className="font-mono text-[13px]">{a}</span> {i === 0 && <span className="text-muted">{s.name}</span>}
                </div>
              ))}
            </td>
            <td className={cx(CELL, 'whitespace-nowrap text-right tabular-nums', s.real_loss ? 'font-medium text-crit' : 'text-muted')}>
              {s.real_loss && '✕ '}
              {s.addresses.length === 0 ? '—' : lossText(s.lost)}
            </td>
            {[s.best, s.typical, s.worst].map((v, n) => (
              <td key={n} className={cx(CELL, 'whitespace-nowrap text-right tabular-nums')}>
                {time(v)}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  )
}
