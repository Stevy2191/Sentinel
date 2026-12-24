import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { useOwnArticles } from '../help/own'
import { timeZones } from '../time/zones'
import { Button, Modal, Select, TextInput } from '../ui'
import { parseSetting, type SettingDef } from './settings'

export interface SettingFieldProps {
  def: SettingDef
  value: string
  onChange: (value: string) => void
  required?: boolean
}

/** The control for one setting's value. */
export function SettingField({ def, value, onChange, required }: SettingFieldProps) {
  if (def.kind === 'time_zone') {
    return <Select label={def.name} required={required} value={value} onChange={(e) => onChange(e.target.value)} options={timeZones(value).map((z) => ({ value: z, label: z.replaceAll('_', ' ') }))} />
  }
  if (def.kind === 'runbook') return <RunbookField def={def} value={value} onChange={onChange} />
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
  /** The host or folder, as in `/hosts/12`. */
  of: string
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
  const [text, setText] = useState(String(value ?? ''))
  const path = `${of}/settings/${def.key}`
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
        <SettingField def={def} value={text} onChange={setText} />
        <FormError error={save.error} />
      </form>
    </Modal>
  )
}
