import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { PORT_ROLES } from '../inventory/settings'
import { Select } from '../ui'
import type { Port, Role } from './ports'

/** What a port is for: Sentinel works it out, and a person knows better. */
export function PortRole({ host, port }: { host: number; port: Port }) {
  const client = useQueryClient()
  const mayEdit = can(useMe(), 'inventory.edit')
  const set = useMutation({
    mutationFn: (role: Role | null) => api('PUT', `/hosts/${host}/ports/${port.id}/role`, { role }),
    onSuccess: () => client.invalidateQueries({ queryKey: ['host', host, 'ports'] }),
  })
  if (!mayEdit)
    return (
      <p className="text-sm">
        <span className="text-muted">Role</span> {PORT_ROLES[port.role]}
      </p>
    )
  return (
    <div className="max-w-sm space-y-2">
      <Select
        label="Role"
        value={port.role_set ? port.role : ''}
        disabled={set.isPending}
        onChange={(e) => set.mutate((e.target.value || null) as Role | null)}
        help={port.role_set ? 'Chosen by a person.' : port.role_reason}
        options={[{ value: '', label: port.role_set ? 'Automatic' : `Automatic: ${PORT_ROLES[port.role]}` }, ...(Object.keys(PORT_ROLES) as Role[]).map((r) => ({ value: r, label: PORT_ROLES[r] ?? r }))]}
      />
      <FormError error={set.error} shown={[]} />
    </div>
  )
}
