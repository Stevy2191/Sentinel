import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { Confirm } from '../feedback/Confirm'
import { Button, Card } from '../ui'
import { usualOf } from './kinds'
import type { Service } from './service'

/** Which way traffic usually goes, and a way to say that it changed for good. */
export function UsualCard({ service }: { service: Service }) {
  const client = useQueryClient()
  const mayEdit = can(useMe(), 'inventory.edit')
  const [asking, setAsking] = useState(false)
  const save = useMutation({
    // Without it, the next check writes down what is there then.
    mutationFn: () => api('PUT', `/services/${service.id}`, { name: service.name, params: { ...service.params, usual: undefined }, secrets: {} }),
    onSuccess: async () => {
      setAsking(false)
      await client.invalidateQueries()
    },
  })
  const usual = usualOf(service)
  if (usual === null) return null
  return (
    <Card title="How it usually is" actions={mayEdit && service.status && service.status.state !== 'OK' && <Button size="sm" onClick={() => setAsking(true)}>This is how it should be</Button>}>
      <p className="break-words font-mono text-sm">{usual}</p>
      {asking && (
        <Confirm title="Is this how it should be from now on?" action="Yes, from now on" danger={false} busy={save.isPending} error={save.error} onConfirm={() => save.mutate()} onClose={() => setAsking(false)}>
          The next check writes down what it sees then. After that, Sentinel tells you when it is anything else.
        </Confirm>
      )}
    </Card>
  )
}
