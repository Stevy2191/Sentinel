import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Picker } from '../list/Picker'
import type { Picked } from '../list/picking'
import { LIVE } from '../live/live'
import { StateBadge } from '../status/StateBadge'
import type { ServiceState } from '../status/states'
import { Button, Card, Modal } from '../ui'
import type { Service } from './service'

interface Dependency {
  id: number
  name: string
  host: string
  state: ServiceState | null
}

interface Dependencies {
  depends_on: Dependency[]
  needed_by: Dependency[]
  /** Outside the person's sites. */
  hidden: number
}

const MOST = 20

/** Services this one cannot work without, such as its database. */
export function DependenciesCard({ service }: { service: Service }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [editing, setEditing] = useState(false)
  const all = useQuery({ queryKey: ['service', service.id, 'dependencies'], queryFn: ({ signal }) => api<Dependencies>('GET', `/services/${service.id}/dependencies`, undefined, signal), meta: LIVE })
  const d = all.data
  return (
    <Card
      title="Depends on"
      actions={
        mayEdit &&
        d && (
          <button type="button" className="text-brand hover:underline" onClick={() => setEditing(true)}>
            Change
          </button>
        )
      }
    >
      {all.isError && !d ? (
        <p className="text-sm text-muted">Could not load it: {all.error.message}</p>
      ) : !d ? (
        <div className="h-12 animate-pulse rounded bg-raised" />
      ) : (
        <div className="space-y-4">
          {d.depends_on.length === 0 ? <p className="text-sm text-muted">Nothing but its host.</p> : <Rows of={d.depends_on} />}
          {d.needed_by.length > 0 && (
            <div>
              <h3 className="mb-1 text-sm text-muted">Needed by</h3>
              <Rows of={d.needed_by} />
            </div>
          )}
          {d.hidden > 0 && <p className="text-sm text-muted">{d.hidden} more outside your sites</p>}
        </div>
      )}
      {editing && d && <DependenciesDialog service={service} now={d.depends_on} onClose={() => setEditing(false)} />}
    </Card>
  )
}

function Rows({ of }: { of: Dependency[] }) {
  return (
    <ul className="md:max-h-64 space-y-1.5 overflow-y-auto text-sm">
      {of.map((s) => (
        <li key={s.id} className="flex items-center gap-3">
          <Link to={`/services/${s.id}`} className="min-w-0 break-words text-brand hover:underline">
            {s.host}: {s.name}
          </Link>
          {s.state && s.state !== 'ok' && <StateBadge of="service" state={s.state} />}
        </li>
      ))}
    </ul>
  )
}

function DependenciesDialog({ service, now, onClose }: { service: Service; now: Dependency[]; onClose: () => void }) {
  const client = useQueryClient()
  const [picked, setPicked] = useState<Picked[]>(() => now.map((s) => ({ id: s.id, name: `${s.host}: ${s.name}` })))
  const save = useMutation({
    mutationFn: () => api('PUT', `/services/${service.id}/dependencies`, { depends_on: picked.map((p) => p.id) }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`What does ${service.name} depend on?`}
      description="While one of these is critical, nobody is told about problems of this service."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate()}>
            Save
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <Picker of="services" label="Find a service or host" picked={picked} onChange={setPicked} without={[service.id]} most={MOST} />
        <FormError error={save.error} />
      </div>
    </Modal>
  )
}
