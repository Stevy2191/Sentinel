import { Link } from 'react-router'
import type { ServiceStatus } from '../status/types'
import { bytes } from '../system/health'
import { Card, cx } from '../ui'
import { fullIn, type Disk } from './server'

interface DiskTableProps {
  disks: Disk[]
  /** The check that watches one. */
  check: (name: string) => ServiceStatus | undefined
}

const BAR = { warning: 'bg-warn', critical: 'bg-crit' } as Record<string, string>
const TEXT = { warning: 'text-warn', critical: 'text-crit' } as Record<string, string>

/** How full each disk is, and when it is full. The color is that of its check. */
export function DiskTable({ disks, check: checkOf }: DiskTableProps) {
  if (disks.length === 0) return null
  return (
    <Card title="Disks" detail="how full they are">
      <div className="overflow-x-auto">
        <table className="w-full min-w-[32rem] text-sm" aria-label="Disks">
          <thead>
            <tr className="border-b border-line text-left text-xs text-muted">
              <th className="py-1.5 pr-4 font-medium">Disk</th>
              <th className="w-2/5 py-1.5 pr-4 font-medium">Used</th>
              <th className="py-1.5 pr-4 font-medium">Space</th>
              <th className="py-1.5 font-medium">Full in</th>
            </tr>
          </thead>
          <tbody>
            {disks.map((d) => {
              const check = checkOf(d.name)
              const state = check?.state ?? ''
              return (
                <tr key={d.name} className="border-b border-line/60 last:border-0">
                  <th scope="row" className="break-all py-2 pr-4 text-left font-mono text-xs font-normal">
                    {check ? (
                      <Link to={`/services/${check.id}`} className="text-brand hover:underline">
                        {d.name}
                      </Link>
                    ) : (
                      d.name
                    )}
                  </th>
                  <td className="py-2 pr-4">
                    <div className="flex items-center gap-3">
                      <div aria-hidden className="h-2 min-w-12 flex-1 overflow-hidden rounded-full bg-raised">
                        <div className={cx('h-full rounded-full', BAR[state] ?? 'bg-brand')} style={{ width: `${Math.min(100, d.percent)}%` }} />
                      </div>
                      <span className={cx('w-16 whitespace-nowrap text-right tabular-nums', TEXT[state])}>
                        {TEXT[state] && <span aria-hidden>{state === 'critical' ? '✕ ' : '▲ '}</span>}
                        {Math.round(d.percent)}%
                      </span>
                    </div>
                  </td>
                  <td className="whitespace-nowrap py-2 pr-4 text-muted">{d.used_bytes !== null && d.total_bytes !== null ? `${bytes(d.used_bytes)} of ${bytes(d.total_bytes)}` : '—'}</td>
                  <td className={cx('py-2', d.full_in_days !== null && d.full_in_days < 7 ? 'text-warn' : d.full_in_days === null && 'text-muted')}>{fullIn(d)}</td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </Card>
  )
}
