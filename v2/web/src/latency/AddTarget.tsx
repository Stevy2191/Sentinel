import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Picker } from '../list/Picker'
import type { Service } from '../service/service'
import { draftToParams, LATENCY, type ParamDraft } from '../service/kinds'
import { ServiceFields } from '../service/ServiceFields'
import { Button, Modal, TextInput } from '../ui'

/** A new latency target: a service on a host, like any other check. */
export function AddTarget({ onClose }: { onClose: () => void }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const [picked, setPicked] = useState<Array<{ id: number; name: string }>>([])
  const [name, setName] = useState('Latency')
  const [params, setParams] = useState<ParamDraft>({})
  const host = picked[0]
  const add = useMutation({
    mutationFn: () => api<Service>('POST', `/hosts/${host?.id}/services`, { kind: 'latency', name: name.trim(), params: draftToParams(LATENCY, params) }),
    onSuccess: async (s) => {
      await client.invalidateQueries()
      void navigate(`/latency/${s.id}`)
    },
  })
  const taken = add.error instanceof ApiError && add.error.status === 409 ? add.error.message : undefined
  const fields = add.error instanceof ApiError ? Object.keys(add.error.fields) : []
  return (
    <Modal
      open
      onClose={onClose}
      title="Add a latency target"
      description={LATENCY.about}
      size="lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="target" busy={add.isPending} disabled={!host}>
            Add target
          </Button>
        </>
      }
    >
      <form
        id="target"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          if (host) add.mutate()
        }}
      >
        <Picker of="hosts" label="Host" picked={picked} onChange={setPicked} most={1}>
          <p className="text-sm text-muted">For the router of a provider, choose the firewall in front of it and enter the router’s address below.</p>
        </Picker>
        <TextInput label="Name" required maxLength={128} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(add.error, 'name') ?? taken} />
        <ServiceFields def={LATENCY} value={params} onChange={setParams} secrets={{}} onSecrets={() => undefined} error={add.error} />
        {!taken && <FormError error={add.error} shown={fields} />}
      </form>
    </Modal>
  )
}
