import { Link } from 'react-router'
import { HoverGraph } from '../status/HoverGraph'
import { StateBadge } from '../status/StateBadge'
import type { ServiceStatus } from '../status/types'
import { Time } from '../time/Time'

interface ServiceTableProps {
  services: ServiceStatus[]
  /** Also when it was last checked and since when it is like this. */
  times?: boolean
}

/** A host's services: state, name and what the last check said. */
export function ServiceTable({ services, times }: ServiceTableProps) {
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-sm" aria-label="Services">
        <thead className="text-left text-xs text-muted">
          <tr className="border-b border-line">
            <th className="w-28 py-2 pr-3 font-medium">State</th>
            <th className="py-2 pr-3 font-medium">Service</th>
            <th className="py-2 pr-3 font-medium">Now</th>
            {times && <th className="py-2 pr-3 font-medium">Since</th>}
            {times && <th className="py-2 font-medium">Checked</th>}
          </tr>
        </thead>
        <tbody>
          {services.map((s) => (
            <tr key={s.id} className="border-b border-line/60 last:border-0">
              <td className="py-2.5 pr-3 align-top">
                <StateBadge of="service" state={s.state} soft={s.soft} />
              </td>
              <td className="py-2.5 pr-3 align-top">
                <HoverGraph of={{ service: s.id }}>
                  <Link to={`/services/${s.id}`} className="font-medium text-brand hover:underline">
                    {s.name}
                  </Link>
                </HoverGraph>
              </td>
              <td className="py-2.5 pr-3 align-top">
                <span className="line-clamp-2 break-words text-muted">{s.output || '—'}</span>
              </td>
              {times && <td className="py-2.5 pr-3 align-top">{s.since ? <Time at={s.since} style="relative" /> : '—'}</td>}
              {times && <td className="py-2.5 align-top text-muted">{s.last_check ? <Time at={s.last_check} style="relative" /> : '—'}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
