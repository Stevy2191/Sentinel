import { useState } from 'react'
import { bits } from '../status/graph'
import { Card } from '../ui'
import { Load } from './Load'
import { PortDialog } from './PortDialog'
import { busiest, loadOf, trafficOf, usePorts } from './ports'

/** The ports with the most traffic right now. */
export function BusiestPorts({ host, onAll }: { host: number; onAll: () => void }) {
  const ports = usePorts(host).data ?? []
  const [open, setOpen] = useState<number | null>(null)
  if (ports.length === 0) return null
  const top = busiest(ports, 5)
  const shown = ports.find((p) => p.id === open)
  return (
    <Card
      tight
      title="Busiest ports"
      detail="right now"
      actions={
        <button type="button" className="text-brand hover:underline" onClick={onAll}>
          All interfaces
        </button>
      }
    >
      {top.length === 0 ? (
        <p className="text-sm text-muted">{ports.some((p) => trafficOf(p) !== null) ? 'No traffic right now.' : 'Traffic shows after about ten minutes.'}</p>
      ) : (
        <table className="w-full table-fixed text-sm" aria-label="Busiest ports">
          <thead className="text-left text-xs text-muted">
            <tr className="border-b border-line">
              <th className="py-2 pr-3 font-medium">Port</th>
              <th className="w-20 py-2 pr-3 text-right font-medium">In</th>
              <th className="w-20 py-2 pr-3 text-right font-medium">Out</th>
              <th className="w-28 py-2 font-medium">Load</th>
            </tr>
          </thead>
          <tbody>
            {top.map((p) => (
              <tr key={p.id} className="border-b border-line/60 last:border-0">
                <td className="py-1.5 pr-3">
                  <button type="button" className="text-left font-medium text-brand hover:underline" onClick={() => setOpen(p.id)}>
                    {p.name}
                  </button>
                  {p.description && <span className="block truncate text-xs text-muted" title={p.description}>{p.description}</span>}
                </td>
                <td className="whitespace-nowrap py-1.5 pr-3 text-right tabular-nums">{bits(p.values['port.in'] ?? 0)}</td>
                <td className="whitespace-nowrap py-1.5 pr-3 text-right tabular-nums">{bits(p.values['port.out'] ?? 0)}</td>
                <td className="py-1.5">
                  <Load percent={loadOf(p)} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {shown && <PortDialog host={host} port={shown} onClose={() => setOpen(null)} />}
    </Card>
  )
}
