import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { isAddress } from './latency'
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
  const [name, setName] = useState<string | null>(null)
  const [params, setParams] = useState<ParamDraft>({})
  const host = picked[0]
  // Several targets on one host need names that tell them apart.
  const shown = name ?? (params.target ? `Latency to ${params.target}` : 'Latency')
  const add = useMutation({
    mutationFn: () => api<Service>('POST', `/hosts/${host?.id}/services`, { kind: 'latency', name: shown.trim(), params: draftToParams(LATENCY, params) }),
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
          {!host && <span className="mr-auto self-center text-sm text-muted">Choose a host first.</span>}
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
        <div role="group" aria-labelledby="target-host" className="space-y-1.5">
          <h3 id="target-host" className="text-sm font-medium">
            Host it belongs to <span aria-hidden className="text-crit">*</span>
          </h3>
          <Picker
            of="hosts"
            label="Host"
            placeholder="Search your hosts"
            picked={picked}
            onChange={setPicked}
            most={1}
            none={(text, clear) =>
              isAddress(text) ? (
                <span className="flex flex-wrap items-center gap-2">
                  <span className="break-all">None of your hosts is {text}.</span>
                  <Button
                    size="sm"
                    onClick={() => {
                      setParams({ ...params, target: text })
                      clear()
                    }}
                  >
                    Ping {text} anyway
                  </Button>
                </span>
              ) : undefined
            }
          >
            <p className="text-muted">
              {params.target && !host ? (
                <>
                  <strong className="break-all font-medium text-fg">{params.target}</strong> will be pinged. Now choose the host to show it on, such as your firewall.
                </>
              ) : (
                'For something outside, such as your provider’s router or 1.1.1.1, choose your firewall here and enter the address below.'
              )}
            </p>
          </Picker>
        </div>
        <TextInput label="Name" required maxLength={128} value={shown} onChange={(e) => setName(e.target.value)} error={fieldError(add.error, 'name') ?? taken} />
        <ServiceFields def={LATENCY} value={params} onChange={setParams} secrets={{}} onSecrets={() => undefined} error={add.error} />
        {!taken && <FormError error={add.error} shown={fields} />}
      </form>
    </Modal>
  )
}
