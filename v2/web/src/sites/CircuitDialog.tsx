import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { usePorts } from '../devices/ports'
import { FormError } from '../feedback/FormError'
import { useFolders } from '../inventory/queries'
import { Button, Field, Modal, Select, TextInput } from '../ui'
import { circuitDraft, circuitInput, type Circuit, type CircuitDraft } from './circuits'
import { portOptions, useHostsNear } from './devices'

interface CircuitDialogProps {
  site: { id: number; name: string }
  /** The one to change; a new one when left out. */
  circuit?: Circuit
  onClose: () => void
}

const FORM = 'circuit'

/** What to know about an internet line or a link, above all when it is down. */
export function CircuitDialog({ site, circuit, onClose }: CircuitDialogProps) {
  const client = useQueryClient()
  const [draft, setDraft] = useState(() => circuitDraft(circuit))
  const set = (part: Partial<CircuitDraft>) => setDraft((d) => ({ ...d, ...part }))
  const devices = useHostsNear(site.id).filter((h) => h.kind === 'network' || String(h.id) === draft.host)
  const sites = (useFolders().data ?? []).filter((f) => f.site && f.id !== site.id)
  const ports = usePorts(Number(draft.host), draft.host !== '')
  const save = useMutation({
    mutationFn: () => (circuit ? api('PUT', `/circuits/${circuit.id}`, circuitInput(draft)) : api('POST', `/folders/${site.id}/circuits`, circuitInput(draft))),
    onSuccess: async () => {
      await Promise.all([client.invalidateQueries({ queryKey: ['circuits'] }), client.invalidateQueries({ queryKey: ['redundancy'] }), client.invalidateQueries({ queryKey: ['maps'] })])
      onClose()
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={circuit ? `Edit ${circuit.name}` : `Add a circuit to ${site.name}`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={FORM} busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id={FORM}
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Name" required maxLength={100} value={draft.name} onChange={(e) => set({ name: e.target.value })} help="Such as Fiber, or Link to Annex." error={error('name')} />
          <Select
            label="Used for"
            value={draft.used_for}
            onChange={(e) => set({ used_for: e.target.value as Circuit['used_for'] })}
            options={[
              { value: 'primary', label: 'Primary' },
              { value: 'backup', label: 'Backup' },
            ]}
            error={error('used_for')}
          />
          <Select
            label="Leads to"
            value={draft.to}
            onChange={(e) => set({ to: e.target.value })}
            options={[{ value: '', label: 'The internet' }, ...sites.map((f) => ({ value: String(f.id), label: f.name }))]}
            help="Another site shows on the map of the sites."
            error={error('leads_to')}
          />
          <Select
            label="Device"
            value={draft.host}
            onChange={(e) => set({ host: e.target.value, port: '' })}
            options={[{ value: '', label: 'None' }, ...devices.map((h) => ({ value: String(h.id), label: h.name }))]}
            help={circuit?.port_hidden ? 'It is on a device that you may not see, and stays there unless you choose another.' : 'Where it is plugged in.'}
          />
          <Select
            label="Port"
            value={draft.port}
            disabled={draft.host === ''}
            onChange={(e) => set({ port: e.target.value })}
            options={[{ value: '', label: draft.host !== '' && ports.isPending ? 'Loading…' : 'None' }, ...portOptions(ports.data, draft.port)]}
            help={draft.host !== '' && ports.data?.length === 0 ? 'Sentinel reads no ports of this device.' : 'It says whether the circuit is up, and how busy.'}
            error={error('port_id')}
          />
          <TextInput label="Speed in, Mb/s" inputMode="decimal" value={draft.down} onChange={(e) => set({ down: e.target.value })} help="What was ordered. Left empty: the speed of the port." error={error('down_bps')} />
          <TextInput label="Speed out, Mb/s" inputMode="decimal" value={draft.up} onChange={(e) => set({ up: e.target.value })} help="Only when it differs." error={error('up_bps')} />
          <TextInput label="Provider" maxLength={100} value={draft.provider} onChange={(e) => set({ provider: e.target.value })} error={error('provider')} />
          <TextInput label="Circuit or account number" maxLength={100} value={draft.reference} onChange={(e) => set({ reference: e.target.value })} error={error('reference')} />
          <TextInput label="Phone" type="tel" maxLength={50} value={draft.phone} onChange={(e) => set({ phone: e.target.value })} help="Who to call when it is down." error={error('phone')} />
        </div>
        <Field label="Notes" error={error('notes')}>
          {({ id, describedBy, invalid }) => <textarea id={id} rows={3} maxLength={2000} value={draft.notes} onChange={(e) => set({ notes: e.target.value })} aria-describedby={describedBy} aria-invalid={invalid || undefined} className="w-full rounded-md border border-line bg-bg px-3 py-2 text-sm" />}
        </Field>
        <FormError error={save.error} shown={['name', 'used_for', 'port_id', 'leads_to', 'down_bps', 'up_bps', 'provider', 'reference', 'phone', 'notes']} />
      </form>
    </Modal>
  )
}
