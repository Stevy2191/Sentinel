import { useState } from 'react'
import { Link } from 'react-router'
import { fullTitle } from '../problems/problems'
import { Card, ScrollBox, STICKY_HEAD, cx } from '../ui'
import { percent, type Figures } from './figures'

/** How many are shown at first. */
const FEW = 4

/** The checks that raised the most problems, ten at most: ones to fix or
 * tune. */
export function Noisiest({ rows }: { rows: Figures['noisiest'] }) {
  const [all, setAll] = useState(false)
  return (
    <Card
      title="Noisiest"
      detail="last 7 days"
      actions={
        rows.length > FEW && (
          <button type="button" aria-expanded={all} onClick={() => setAll(!all)} className="text-brand hover:underline">
            {all ? 'Show fewer' : `Show all ${rows.length}`}
          </button>
        )
      }
    >
      {rows.length === 0 ? (
        <p className="text-sm text-muted">Nothing was raised.</p>
      ) : (
        <table className="w-full text-sm" aria-label="Noisiest checks">
          <thead className={STICKY_HEAD}>
            <tr>
              <th className="py-2 pr-3 font-medium">Check</th>
              <th className="whitespace-nowrap py-2 text-right font-medium">Times fired</th>
            </tr>
          </thead>
          <tbody>
            {rows.slice(0, all ? undefined : FEW).map((n) => (
              <tr key={n.problem_id} className="border-b border-line/60 last:border-0">
                <td className="break-words py-2 pr-3">
                  <Link to={`/problems/${n.problem_id}`} className="hover:text-brand hover:underline">
                    {fullTitle(n, n.host.name)}
                  </Link>
                </td>
                <td className="py-2 text-right tabular-nums">{n.times.toLocaleString('en-US')}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  )
}

const BY = [
  { key: 'categories', label: 'Category', none: 'No category' },
  { key: 'sites', label: 'Site', none: 'No site' },
] as const

/** How much of the time hosts were up, by category or site. `hosts` is how
 * many there are in all: those that are not counted get a row, so the
 * numbers add up to the top line. */
export function AvailabilityCard({ of, hosts }: { of: Figures['availability']; hosts: number }) {
  const [chosen, setChosen] = useState<(typeof BY)[number]['key'] | null>(null)
  const categorized = of.categories.some((c) => c.name !== null)
  const key = categorized ? (chosen ?? 'categories') : 'sites'
  const by = BY.find((b) => b.key === key) ?? BY[0]
  if (of.sites.length === 0) return null
  const left = hosts - of[key].reduce((n, a) => n + a.hosts, 0)
  return (
    <Card
      title="Availability"
      detail="how much of the time hosts were up"
      actions={
        categorized && (
        <div role="group" aria-label="Availability by" className="flex gap-1">
          {BY.map((b) => (
            <button
              key={b.key}
              type="button"
              aria-pressed={b.key === key}
              onClick={() => setChosen(b.key)}
              className={cx('h-8 rounded-md px-3 text-sm', b.key === key ? 'bg-primary text-on-primary' : 'border border-line bg-raised hover:bg-raised/70')}
            >
              {b.label}
            </button>
          ))}
        </div>
        )
      }
    >
      <ScrollBox label="Availability">
        <table className="w-full text-sm" aria-label="Availability">
          <thead className={STICKY_HEAD}>
            <tr>
              <th className="py-2 pr-3 font-medium">{by.label}</th>
              <th className="py-2 pr-3 text-right font-medium">Hosts</th>
              <th className="py-2 pr-3 text-right font-medium">Last 24 hours</th>
              <th className="py-2 text-right font-medium">Last 30 days</th>
            </tr>
          </thead>
          <tbody className="tabular-nums">
            {of[key].map((a) => (
              <tr key={a.name ?? ''} className="border-b border-line/60 last:border-0">
                <td className={cx('break-words py-2 pr-3', a.name === null && 'text-muted')}>{a.name ?? by.none}</td>
                <td className="py-2 pr-3 text-right">{a.hosts.toLocaleString('en-US')}</td>
                <td className="py-2 pr-3 text-right">{percent(a.day_pct)}</td>
                <td className="py-2 text-right">{percent(a.month_pct)}</td>
              </tr>
            ))}
            {left > 0 && (
              <tr className="text-muted">
                <td className="py-2 pr-3">Not counted</td>
                <td className="py-2 pr-3 text-right">{left.toLocaleString('en-US')}</td>
                <td className="py-2 pr-3 text-right">–</td>
                <td className="py-2 text-right">–</td>
              </tr>
            )}
          </tbody>
        </table>
      </ScrollBox>
    </Card>
  )
}
