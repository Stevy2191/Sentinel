import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Button } from '../ui'
import type { Port } from './ports'

/** Whether someone is told when a port is in trouble: when it has a check. */
export function PortAlerts({ host, port, bundle }: { host: number; port: Port; bundle?: Port }) {
  const client = useQueryClient()
  const mayEdit = can(useMe(), 'inventory.edit')
  const add = useMutation({
    mutationFn: () => api('POST', `/hosts/${host}/services`, { name: `Interface ${port.name}`, kind: 'snmp', params: { part: 'port', instance: String(port.id) } }),
    onSuccess: () => client.invalidateQueries(),
  })
  // The bundle speaks for its ports.
  const by = port.service_id ?? bundle?.service_id
  return (
    <div className="space-y-2 text-sm">
      <h3 className="font-medium">Alerts</h3>
      <div className="flex flex-wrap items-center gap-3">
        {by ? (
          <>
            On
            <Link to={`/services/${by}`} className="text-brand hover:underline">
              {port.service_id === null ? `The check of ${bundle?.name}` : 'Its check'}
            </Link>
          </>
        ) : (
          <>
            Off
            {mayEdit && !port.gone && (
              <Button size="sm" busy={add.isPending} onClick={() => add.mutate()}>
                Turn on
              </Button>
            )}
          </>
        )}
      </div>
      <FormError error={add.error} shown={[]} />
    </div>
  )
}
