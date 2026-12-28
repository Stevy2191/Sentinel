import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { amount, bits } from '../status/graph'
import { monthName, usePortMonths } from './ports'

const HEAD = ['95th in', '95th out', 'Total in', 'Total out', 'Measured']

/** What went through a port each month, or through several together. */
export function MonthTable({ host, ports }: { host: number; ports: number[] }) {
  const months = usePortMonths(host, ports)
  if (months.isError) return <ErrorState error={months.error} what="the months" onRetry={() => void months.refetch()} />
  if (months.isPending) return <div className="h-32 animate-pulse rounded bg-raised" />
  if (months.data.months.length === 0) return <EmptyState title="Nothing measured yet">The first traffic shows after about ten minutes.</EmptyState>
  const cell = (n: number | null, as: (n: number) => string) => (n === null ? '—' : as(n))
  return (
    <div className="max-h-72 overflow-auto">
      <table className="w-full text-sm" aria-label="Traffic by month">
        <thead className="sticky top-0 bg-surface text-xs text-muted">
          <tr className="border-b border-line">
            <th className="py-2 pr-3 text-left font-medium">Month</th>
            {HEAD.map((h) => (
              <th key={h} className="py-2 pl-3 text-right font-medium">
                {h}
              </th>
            ))}
          </tr>
        </thead>
        <tbody className="tabular-nums">
          {months.data.months.map((m) => (
            <tr key={m.month} className="border-b border-line/60 last:border-0">
              <th scope="row" className="whitespace-nowrap py-2 pr-3 text-left font-normal">
                {monthName(m.month)}
              </th>
              {[cell(m.in_p95, bits), cell(m.out_p95, bits), cell(m.in_bytes, amount), cell(m.out_bytes, amount), share(m.measured)].map((v, i) => (
                <td key={HEAD[i]} className="whitespace-nowrap py-2 pl-3 text-right">
                  {v}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/** Nothing is "0%" that has numbers. */
const share = (part: number) => (part < 0.01 ? '<1%' : `${Math.round(part * 100)}%`)
