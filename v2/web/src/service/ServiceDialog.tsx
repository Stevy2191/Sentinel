import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { EditOwnDialog } from '../agents/EditOwnDialog'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Modal, TextInput } from '../ui'
import { SettingField } from '../inventory/SettingDialog'
import { MEDIA_LEVELS } from '../media/levels'
import { VIRT_LEVELS } from '../virt/levels'
import { SETTINGS, parseSetting, settingInput } from '../inventory/settings'
import { KINDS, SNMP_VALUE, draftToParams, isFile, isJob, isLog, isProgram, isValue, kindDef, paramsToDraft, type Kind, type KindDef, type ParamDraft } from './kinds'
import { PushUrl } from './PushUrl'
import type { Service } from './service'
import { ServiceFields } from './ServiceFields'

interface ServiceDialogProps {
  host: number
  /** To change it; without one, a new service is added. */
  service?: Service
  /** The kind of the new one, when that is clear already. */
  kind?: Kind
  onClose: () => void
}

/** Adds a check to a host, or changes one. */
export function ServiceDialog(props: ServiceDialogProps) {
  const { service, onClose } = props
  return service && (isFile(service) || isJob(service) || isProgram(service) || isLog(service)) ? <EditOwnDialog service={service} onClose={onClose} /> : <AnyDialog {...props} />
}

function AnyDialog({ host, service, kind, onClose }: ServiceDialogProps) {
  const client = useQueryClient()
  const [def, setDef] = useState<KindDef | undefined>(() => (service ? kindDef(service.kind, service.params) : kind && kindDef(kind)))
  const [name, setName] = useState(service?.name ?? '')
  const [params, setParams] = useState<ParamDraft>(() => (service && def ? paramsToDraft(def, service.params) : {}))
  // A value of a device can have levels of its own, and a port has several.
  const isPort = service?.kind === 'snmp' && service.params.part === 'port'
  const levelsDefs = !service || !['snmp', 'agent', 'media', 'virt'].includes(service.kind) ? [] : [...SETTINGS, ...MEDIA_LEVELS, ...VIRT_LEVELS].filter((s) => (isPort ? s.key.startsWith('levels.port_') : s.key === `levels.${String(service.params.metric)}`))
  const ownLevels = (key: string) => (isPort ? (service.params.levels as Record<string, unknown> | undefined)?.[key.slice('levels.'.length)] : service?.params.levels)
  const [levels, setLevels] = useState<Record<string, string>>(() => Object.fromEntries(levelsDefs.map((d) => [d.key, settingInput(ownLevels(d.key))])))
  const [secrets, setSecrets] = useState<Record<string, string>>({})
  /** Without those that are left to rules and folders. */
  const typedLevels = () => {
    const set = levelsDefs.filter((d) => levels[d.key]).map((d) => [d.key.slice('levels.'.length), parseSetting(d, levels[d.key] ?? '')] as const)
    return set.length === 0 ? undefined : isPort ? Object.fromEntries(set) : set[0]?.[1]
  }
  const save = useMutation({
    mutationFn: () => {
      const typed = Object.fromEntries(Object.entries(secrets).filter(([, v]) => v !== ''))
      // A media server or a hypervisor may move, and stays the one it is.
      const moves = service && ['media', 'virt'].includes(service.kind) && service.params.part === 'answers'
      const fixed = service && ['self', 'snmp', 'agent', 'media', 'virt'].includes(service.kind) && !isValue(service.kind, service.params) && !moves
      const typedParams = def ? { ...draftToParams(def, params), ...(moves && { part: service.params.part, app: service.params.app }) } : {}
      const body = { name: name.trim(), params: fixed ? { ...service.params, ...(levelsDefs.length > 0 && { levels: typedLevels() }) } : typedParams, secrets: typed }
      return service ? api<Service>('PUT', `/services/${service.id}`, body) : api<Service>('POST', `/hosts/${host}/services`, { kind: def?.kind, ...body })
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
          {[...KINDS, SNMP_VALUE].map((k) => (
            <li key={k.kind}>
              <button
                type="button"
                className="h-full w-full rounded-lg border border-line px-4 py-3 text-left hover:border-brand hover:bg-raised"
                onClick={() => {
                  setDef(k)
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
                setDef(undefined)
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
        {levelsDefs.length > 0 && (
          <>
            <h3 className="font-medium">When it is a problem</h3>
            {levelsDefs.map((d) => (
              <div key={d.key} className="space-y-2">
                {isPort && <h4 className="text-sm font-medium">{d.name}</h4>}
                <SettingField def={d} value={levels[d.key] ?? ''} onChange={(v) => setLevels({ ...levels, [d.key]: v })} />
              </div>
            ))}
            <p className="text-sm text-muted">{leftEmpty(service?.kind, isPort)}</p>
          </>
        )}
        {!taken && <FormError error={save.error} shown={fields} />}
      </form>
    </Modal>
  )
}

function leftEmpty(kind: string | undefined, port: boolean): string {
  if (port) return 'Left empty, the levels come from rules and folders.'
  // Folders and rules have none for those.
  if (kind === 'media') return 'Left empty, Sentinel uses levels that fit most media servers.'
  if (kind === 'virt') return 'Left empty, Sentinel uses levels that fit most hypervisors.'
  return `Left empty, the levels come from rules, folders or the ${kind === 'agent' ? 'profile of its system' : 'device profile'}.`
}
