import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api, ApiError } from '../api/client'
import { FormError } from '../feedback/FormError'
import { useHost } from '../host/host'
import type { Service } from '../service/service'
import { Button, Modal } from '../ui'
import { FileFields } from './FileFields'
import { FoundBox } from './FoundBox'
import { toDraft, toParams } from './files'

export function EditFileDialog({ service, onClose }: { service: Service; onClose: () => void }) {
  const client = useQueryClient()
  const host = useHost(service.host_id).data?.name
  const [name, setName] = useState(service.name)
  const [draft, setDraft] = useState(() => toDraft(service.params))
  const save = useMutation({
    mutationFn: () => api<Service>('PUT', `/services/${service.id}`, { name: name.trim(), params: toParams(draft) }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  return (
    <Modal
      open
      onClose={onClose}
      title={`Edit ${service.name}`}
      size="lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="file" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="file"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <FileFields host={host ?? 'the server'} name={name} onName={setName} draft={draft} onChange={setDraft} error={save.error} taken={taken} />
        <FoundBox host={service.host_id} path={draft.path} />
        {!taken && <FormError error={save.error} shown={save.error instanceof ApiError ? Object.keys(save.error.fields) : []} />}
      </form>
    </Modal>
  )
}
