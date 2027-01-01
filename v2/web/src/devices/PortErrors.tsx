import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { useGraphData, type GraphValue } from '../graphs/graphs'
import { useWindow } from '../graphs/use-window'
import { Card } from '../ui'
import { ERROR_KINDS, errorKinds } from './error-kinds'
import type { Port } from './ports'

/** What kinds of errors a port had in the last day; nothing without any. */
export function PortErrors({ host, port }: { host: number; port: Port }) {
  const [from, to] = useWindow(24, null)
  const values = useQuery({ queryKey: ['graphs', 'values', 'host', host, 'port', port.id], queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?host=${host}&port=${port.id}`, undefined, signal) })
  const ids = (values.data ?? []).filter((v) => ERROR_KINDS.some((k) => k.metric === v.metric)).map((v) => v.id)
  const data = useGraphData(ids, from, to).data
  const kinds = data ? errorKinds(data.lines, data.step) : []
  if (kinds.length === 0) return null
  return (
    <Card title="Kinds of errors" detail="last 24 hours">
      <table className="w-full text-sm" aria-label="Kinds of errors">
        <thead>
          <tr className="border-b border-line text-left text-xs text-muted">
            <th scope="col" className="py-2 pr-4 font-medium">Kind</th>
            <th scope="col" className="py-2 pr-6 text-right font-medium">Packets</th>
            <th scope="col" className="py-2 font-medium">Usual cause</th>
          </tr>
        </thead>
        <tbody>
          {kinds.map((k) => (
            <tr key={k.name} className="border-b border-line/60 align-top last:border-0">
              <th scope="row" className="whitespace-nowrap py-2 pr-4 text-left font-medium">{k.name}</th>
              <td className="py-2 pr-6 text-right tabular-nums">{k.count.toLocaleString('en-US')}</td>
              <td className="py-2 text-muted">{k.cause}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Card>
  )
}
