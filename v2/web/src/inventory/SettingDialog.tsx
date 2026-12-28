import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { CredentialOrder } from '../credentials/CredentialOrder'
import type { ChosenFor } from '../credentials/credentials'
import { FormError } from '../feedback/FormError'
import { useOwnArticles } from '../help/own'
import { timeZones } from '../time/zones'
import { Button, Checkbox, Modal, Select, TextInput } from '../ui'
import { LevelsField } from './LevelsField'
import { idsOf, parseSetting, PORT_ROLES, rolesOf, settingInput, settingText, type SettingDef } from './settings'

export interface SettingFieldProps {
  def: SettingDef
  value: string
  onChange: (value: string) => void
  required?: boolean
  /** What it is for, where the choices depend on it. */
  at?: ChosenFor
}

/** The control for one setting's value. */
export function SettingField({ def, value, onChange, required, at }: SettingFieldProps) {
  if (def.kind === 'time_zone') {
    return <Select label={def.name} required={required} value={value} onChange={(e) => onChange(e.target.value)} options={timeZones(value).map((z) => ({ value: z, label: z.replaceAll('_', ' ') }))} />
  }
  if (def.kind === 'yes_no') {
    return <Select label={def.name} help={def.about} value={value === 'true' ? value : 'false'} onChange={(e) => onChange(e.target.value)} options={[false, true].map((v) => ({ value: String(v), label: settingText(def.key, v) }))} />
  }
  if (def.kind === 'choice') return <Select label={def.name} help={def.about} value={value} onChange={(e) => onChange(e.target.value)} options={Object.entries(def.options ?? {}).map(([value, label]) => ({ value, label }))} />
  if (def.kind === 'port_roles') return <PortRoles label={def.name} help={def.about} value={rolesOf(value)} onChange={(roles) => onChange(roles.join(','))} />
  if (def.kind === 'levels') return <LevelsField def={def} value={value} onChange={onChange} />
  if (def.kind === 'runbook') return <RunbookField def={def} value={value} onChange={onChange} />
  if (def.kind === 'credentials') return <CredentialOrder label={def.name} help={def.about} value={idsOf(value)} onChange={(ids) => onChange(ids.join(','))} at={{ ...at, ssh: def.key === 'ssh.credentials' }} />
  return (
    <TextInput
      label={def.kind === 'seconds' ? `${def.name} (seconds)` : def.name}
      required={required}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      inputMode={def.kind === 'seconds' || def.kind === 'count' ? 'numeric' : undefined}
      help={def.about}
    />
  )
}

function RunbookField({ def, value, onChange }: SettingFieldProps) {
  const articles = useOwnArticles().data ?? []
  const options = [{ value: '', label: 'None' }, ...articles.map((a) => ({ value: a.slug, label: a.title }))]
  // Until they are loaded, what is set.
  if (value && !options.some((o) => o.value === value)) options.push({ value, label: value })
  return <Select label={def.name} help={def.about} value={value} onChange={(e) => onChange(e.target.value)} options={options} />
}

interface SettingDialogProps {
  of: { host: number } | { folder: number }
  description: string
  def: SettingDef
  value: unknown
  /** It is set right here, so it can go back to the inherited value. */
  here: boolean
  onClose: () => void
}

/** Sets one setting on a host or folder, or lets it inherit again. */
export function SettingDialog({ of, description, def, value, here, onClose }: SettingDialogProps) {
  const client = useQueryClient()
  const [text, setText] = useState(settingInput(value))
  const path = `${'host' in of ? `/hosts/${of.host}` : `/folders/${of.folder}`}/settings/${def.key}`
  const save = useMutation({
    mutationFn: (inherit: boolean) => (inherit ? api('DELETE', path) : api('PUT', path, { value: parseSetting(def, text) })),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={def.name}
      description={description}
      footer={
        <>
          {here && (
            <Button className="mr-auto" disabled={save.isPending} onClick={() => save.mutate(true)}>
              Use the inherited value
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="setting" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="setting"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate(false)
        }}
      >
        <SettingField def={def} value={text} onChange={setText} at={of} />
        <FormError error={save.error} />
      </form>
    </Modal>
  )
}

/** What ports can be for, to pick from. */
export function PortRoles({ label, help, value, onChange }: { label: string; help?: string; value: string[]; onChange: (roles: string[]) => void }) {
  return (
    <fieldset className="space-y-2">
      <legend className="text-sm font-medium">{label}</legend>
      {help && <p className="text-sm text-muted">{help}</p>}
      <div className="grid gap-2 sm:grid-cols-2">
        {Object.entries(PORT_ROLES).map(([role, name]) => (
          <Checkbox key={role} label={name} checked={value.includes(role)} onChange={(e) => onChange(Object.keys(PORT_ROLES).filter((r) => (r === role ? e.target.checked : value.includes(r))))} />
        ))}
      </div>
    </fieldset>
  )
}
