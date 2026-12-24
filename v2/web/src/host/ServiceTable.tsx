import { useState } from 'react'
import { Link } from 'react-router'
import { can, useMe } from '../auth/session'
import { PlannedMark } from '../downtime/PlannedMark'
import { ErrorState } from '../feedback/ErrorState'
import { DeleteServiceDialog } from '../service/DeleteServiceDialog'
import { useService } from '../service/service'
import { ownKind } from '../service/kinds'
import { ServiceDialog } from '../service/ServiceDialog'
import { HoverGraph } from '../status/HoverGraph'
import { StateBadge } from '../status/StateBadge'
import type { ServiceStatus } from '../status/types'
import { Time } from '../time/Time'
import { Button, Modal } from '../ui'

interface ServiceTableProps {
  services: ServiceStatus[]
  /** Also when it was last checked and since when it is like this. */
  times?: boolean
}

/** A host's services: state, name and what the last check said, with Edit and
 * Delete for who may. */
export function ServiceTable({ services, times }: ServiceTableProps) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [open, setOpen] = useState<{ do: 'edit' | 'delete'; service: ServiceStatus } | null>(null)
  const close = () => setOpen(null)
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-sm" aria-label="Services">
        <thead className="text-left text-xs text-muted">
          <tr className="border-b border-line">
            <th className="w-28 py-2 pr-3 font-medium">State</th>
            <th className="py-2 pr-3 font-medium">Service</th>
            <th className="py-2 pr-3 font-medium">Now</th>
            {times && <th className="py-2 pr-3 font-medium">Since</th>}
            {times && <th className="py-2 pr-3 font-medium">Checked</th>}
            {mayEdit && (
              <th className="w-px py-2">
                <span className="sr-only">Change</span>
              </th>
            )}
          </tr>
        </thead>
        <tbody>
          {services.map((s) => (
            <tr key={s.id} className="border-b border-line/60 last:border-0">
              <td className="py-2.5 pr-3 align-top">
                <span className="flex flex-wrap items-center gap-1.5">
                  <StateBadge of="service" state={s.state} soft={s.soft} />
                  {s.in_downtime && <PlannedMark host={s.host.id} />}
                </span>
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
              {times && <td className="py-2.5 pr-3 align-top text-muted">{s.last_check ? <Time at={s.last_check} style="relative" /> : '—'}</td>}
              {mayEdit && (
                <td className="whitespace-nowrap py-1.5 text-right align-top">
                  {!ownKind(s.kind) && (
                    <>
                      <Button size="sm" variant="ghost" aria-label={`Edit ${s.name}`} onClick={() => setOpen({ do: 'edit', service: s })}>
                        Edit
                      </Button>
                      <Button size="sm" variant="ghost" aria-label={`Delete ${s.name}`} onClick={() => setOpen({ do: 'delete', service: s })}>
                        Delete
                      </Button>
                    </>
                  )}
                </td>
              )}
            </tr>
          ))}
        </tbody>
      </table>
      {open?.do === 'edit' && <EditService service={open.service} onClose={close} />}
      {open?.do === 'delete' && <DeleteServiceDialog service={open.service} host={open.service.host.name} onClose={close} />}
    </div>
  )
}

/** The list has no settings: they are loaded first. */
function EditService({ service, onClose }: { service: ServiceStatus; onClose: () => void }) {
  const full = useService(service.id)
  if (full.data) return <ServiceDialog host={full.data.host_id} service={full.data} onClose={onClose} />
  if (!full.isError) return null
  return (
    <Modal open onClose={onClose} title={`Edit ${service.name}`}>
      <ErrorState error={full.error} what="the service" onRetry={() => void full.refetch()} />
    </Modal>
  )
}
