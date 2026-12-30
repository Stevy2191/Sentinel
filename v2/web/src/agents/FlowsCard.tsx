import { formatValue } from '../status/graph'
import { Card } from '../ui'
import type { Flow } from './server'

interface FlowsCardProps {
  title: string
  /** What one is called, over the names. */
  one: string
  flows: Flow[]
  /** What it says, the metric and its unit. */
  columns: Array<[name: string, metric: string, unit: string]>
}

/** What goes through each disk or network card right now. */
export function FlowsCard({ title, one, flows, columns }: FlowsCardProps) {
  if (flows.length === 0) return null
  return (
    <Card title={title} detail="in the last minute">
      <div className="overflow-x-auto">
        <table className="w-full text-sm" aria-label={title}>
          <thead>
            <tr className="border-b border-line text-left text-xs text-muted">
              <th className="py-1.5 font-medium">{one}</th>
              {columns.map(([name]) => (
                <th key={name} className="py-1.5 pl-4 text-right font-medium">
                  {name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {flows.map((f) => (
              <tr key={f.name} className="border-b border-line/60 last:border-0">
                <th scope="row" className="break-all py-2 text-left font-mono text-xs font-normal">
                  {f.name}
                </th>
                {columns.map(([name, metric, unit]) => {
                  const v = f.now[metric]
                  return (
                    <td key={name} className="whitespace-nowrap py-2 pl-4 text-right tabular-nums">
                      {v === undefined ? '—' : formatValue(v, unit)}
                    </td>
                  )
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Card>
  )
}
