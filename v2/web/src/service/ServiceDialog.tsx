import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput } from '../ui'
import { SettingField } from '../inventory/SettingDialog'
import { SETTINGS, parseSetting, settingInput } from '../inventory/settings'
import { KINDS, draftToParams, kindDef, paramsToDraft, type Kind, type ParamDraft } from './kinds'
import { PushUrl } from './PushUrl'
import type { Service } from './service'
import { ServiceFields } from './ServiceFields'

interface ServiceDialogProps {
  host: number
  /** To change it; without one, a new service is added. */
  service?: Service
  onClose: () => void
}

/** Adds a check to a host, or changes one. */
export function ServiceDialog({ host, service, onClose }: ServiceDialogProps) {
  const client = useQueryClient()
  const [kind, setKind] = useState<Kind | null>(service?.kind ?? null)
  const def = kind ? kindDef(kind) : undefined
  const [name, setName] = useState(service?.name ?? '')
  const [params, setParams] = useState<ParamDraft>(() => (service && def ? paramsToDraft(def, service.params) : {}))
  // A value of a device can have levels of its own.
  const levelsDef = service?.kind === 'snmp' ? SETTINGS.find((s) => s.key === `levels.${String(service.params.metric)}`) : undefined
  const [levels, setLevels] = useState(settingInput(service?.params.levels))
  const [secrets, setSecrets] = useState<Record<string, string>>({})
  const save = useMutation({
    mutationFn: () => {
      const typed = Object.fromEntries(Object.entries(secrets).filter(([, v]) => v !== ''))
      const fixed = service && ['self', 'snmp'].includes(service.kind)
      const body = { name: name.trim(), params: fixed ? { ...service.params, ...(levelsDef && { levels: levels ? parseSetting(levelsDef, levels) : undefined }) } : def ? draftToParams(def, params) : {}, secrets: typed }
      return service ? api<Service>('PUT', `/services/${service.id}`, body) : api<Service>('POST', `/hosts/${host}/services`, { kind, ...body })
    },
    onSuccess: async (saved) => {
      await client.invalidateQueries()
      // A push check's address shows this once.
      if (!saved.push?.path) onClose()
    },
  })
  const made = save.data?.push?.path

  if (made)
    return (
      <Modal open onClose={onClose} title={`${save.data?.name} was added`} footer={<Button variant="primary" onClick={onClose}>Done</Button>}>
        <PushUrl path={made} />
      </Modal>
    )
  if (!def)
    return (
      <Modal open onClose={onClose} title="Add a service" description="What should Sentinel check on this host?">
        <ul className="grid gap-2 sm:grid-cols-2">
          {KINDS.map((k) => (
            <li key={k.kind}>
              <button
                type="button"
                className="h-full w-full rounded-lg border border-line px-4 py-3 text-left hover:border-brand hover:bg-raised"
                onClick={() => {
                  setKind(k.kind)
                  setName(k.name)
                }}
              >
                <span className="block text-sm font-semibold">{k.name}</span>
                <span className="block text-xs text-muted">{k.about}</span>
              </button>
            </li>
          ))}
        </ul>
      </Modal>
    )
  // The name is taken: that belongs at the name.
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  const fields = save.error instanceof ApiError ? Object.keys(save.error.fields) : []
  return (
    <Modal
      open
      onClose={onClose}
      title={service ? `Edit ${service.name}` : `Add: ${def.name}`}
      description={def.about}
      size="lg"
      footer={
        <>
          {!service && (
            <Button
              className="mr-auto"
              onClick={() => {
                setKind(null)
                setParams({})
                setSecrets({})
                save.reset()
              }}
            >
              Back
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="service" busy={save.isPending}>
            {service ? 'Save' : 'Add service'}
          </Button>
        </>
      }
    >
      <form
        id="service"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={128} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name') ?? taken} />
        <ServiceFields def={def} value={params} onChange={setParams} secrets={secrets} onSecrets={setSecrets} secretsSet={service?.secrets_set} error={save.error} />
        {levelsDef && (
          <>
            <h3 className="font-medium">When it is a problem</h3>
            <SettingField def={levelsDef} value={levels} onChange={setLevels} />
            <p className="text-sm text-muted">Left empty, the levels come from rules, folders or the device profile.</p>
          </>
        )}
        {!taken && <FormError error={save.error} shown={fields} />}
      </form>
    </Modal>
  )
}
