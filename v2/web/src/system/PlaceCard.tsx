import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { Picker } from '../list/Picker'
import type { Picked } from '../list/picking'
import { Button, Card, Modal } from '../ui'

interface Place {
  host: Picked | null
  found_by: 'person' | 'address' | 'mac_table' | null
}

/** The device that Sentinel's server is plugged into. */
export function PlaceCard() {
  const [editing, setEditing] = useState(false)
  const place = useQuery({ queryKey: ['system-place'], queryFn: ({ signal }) => api<Place>('GET', '/system/place', undefined, signal) })
  const host = place.data?.host
  return (
    <Card title="Sentinel is plugged into">
      {place.isError ? (
        <p className="text-sm text-muted">Could not load it: {place.error.message}</p>
      ) : !place.data ? (
        <div className="h-8 animate-pulse rounded bg-raised" />
      ) : (
        <div className="flex flex-wrap items-center gap-3 text-sm">
          {host ? (
            <>
              <Link to={`/hosts/${host.id}`} className="break-words text-brand hover:underline">
                {host.name}
              </Link>
              {place.data.found_by !== 'person' && <span className="text-muted">Found by Sentinel</span>}
            </>
          ) : (
            <span>Not known. Until it is, Sentinel only works out sites whose first device you named.</span>
          )}
          <Button size="sm" className="ml-auto" onClick={() => setEditing(true)}>
            {host ? 'Change' : 'Choose'}
          </Button>
        </div>
      )}
      {editing && place.data && <PlaceDialog now={place.data} onClose={() => setEditing(false)} />}
    </Card>
  )
}

function PlaceDialog({ now, onClose }: { now: Place; onClose: () => void }) {
  const client = useQueryClient()
  const [picked, setPicked] = useState<Picked[]>(now.host ? [now.host] : [])
  const save = useMutation({
    mutationFn: () => api('PUT', '/system/place', { host_id: picked[0]?.id ?? null }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title="What is Sentinel’s server plugged into?"
      description="The switch, or the host it runs on. Leave it empty to let Sentinel find out."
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
        <Picker of="hosts" label="Find a host" picked={picked} onChange={setPicked} most={1} />
        <FormError error={save.error} />
      </div>
    </Modal>
  )
}
