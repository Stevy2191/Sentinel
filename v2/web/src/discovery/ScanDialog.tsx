import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { ApiError, api } from '../api/client'
import { fieldError } from '../api/field-error'
import { kindLabel, useCredentialChoices } from '../credentials/credentials'
import { FormError } from '../feedback/FormError'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, Checkbox, Field, Modal, Select, TextInput, cx, useToast } from '../ui'
import { DAYS, rangesIn, usePolicies, type Repeat, type Scan } from './discovery'

interface Draft {
  name: string
  method: Scan['method']
  ranges: string
  exclusions: string
  own_public: boolean
  credential_ids: number[]
  policy: string
  folder: string
  rate: string
  repeat: Repeat | ''
  at_time: string
  weekday: string
  every_hours: string
}

const draft = (s?: Scan): Draft => ({
  name: s?.name ?? '',
  method: s?.method ?? 'every',
  ranges: s?.ranges.join('\n') ?? '',
  exclusions: s?.exclusions.join('\n') ?? '',
  own_public: false,
  credential_ids: s?.credentials.map((c) => c.id) ?? [],
  policy: s ? String(s.policy.id) : '',
  folder: s?.folder ? String(s.folder.id) : '',
  rate: String(s?.rate ?? 200),
  repeat: s?.repeat ?? '',
  at_time: s?.at_time ?? '02:00',
  weekday: String(s?.weekday ?? 7),
  every_hours: String(s?.every_hours ?? 6),
})

const SHOWN = ['name', 'ranges', 'exclusions', 'credential_ids', 'policy_id', 'folder_id', 'rate', 'at_time', 'weekday', 'every_hours']

interface AreaProps {
  label: string
  value: string
  onChange: (v: string) => void
  error?: string
  help?: string
  placeholder?: string
  rows: number
  required?: boolean
}

function Area({ label, value, onChange, error, help, placeholder, rows, required }: AreaProps) {
  return (
    <Field label={label} error={error} help={help} required={required}>
      {({ id, describedBy, invalid }) => (
        <textarea
          id={id}
          aria-describedby={describedBy}
          aria-invalid={invalid || undefined}
          required={required}
          rows={rows}
          spellCheck={false}
          placeholder={placeholder}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          className={cx('w-full rounded-md border bg-bg px-3 py-2 font-mono text-sm placeholder:text-muted/70', invalid ? 'border-crit' : 'border-line')}
        />
      )}
    </Field>
  )
}

/** A new scan, or changes to one. */
export function ScanDialog({ scan, onClose, onStarted }: { scan?: Scan; onClose: () => void; onStarted: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const policies = usePolicies()
  const folders = useFolders()
  const [d, setD] = useState(() => draft(scan))
  const set = (part: Partial<Draft>) => setD((now) => ({ ...now, ...part }))
  const choices = useCredentialChoices({ folder: Number(d.folder) || 1 })
  // The first that Sentinel came with: Office.
  const usual = [...(policies.data?.policies ?? [])].sort((a, b) => a.id - b.id)[0]
  const policy = d.policy || String(usual?.id ?? '')
  const save = useMutation({
    mutationFn: async (run: boolean) => {
      const ranges = rangesIn(d.ranges)
      const body = {
        name: d.name.trim() || ranges.slice(0, 2).join(', ').slice(0, 100),
        method: d.method,
        ranges,
        exclusions: rangesIn(d.exclusions),
        own_public: d.own_public,
        credential_ids: d.credential_ids,
        policy_id: Number(policy),
        folder_id: Number(d.folder) || null,
        rate: Number(d.rate),
        repeat: d.repeat || null,
        at_time: d.repeat === 'daily' || d.repeat === 'weekly' ? d.at_time : null,
        weekday: d.repeat === 'weekly' ? Number(d.weekday) : null,
        every_hours: d.repeat === 'hours' ? Number(d.every_hours) : null,
      }
      const made = await api<Scan>(scan ? 'PUT' : 'POST', `/discovery/scans${scan ? `/${scan.id}` : ''}`, body)
      if (run) await api('POST', `/discovery/scans/${made.id}/run`).catch((e: Error) => toast.push({ kind: 'error', title: 'It was saved, but did not start', detail: e.message }))
      return run
    },
    onSuccess: async (run) => {
      await client.invalidateQueries({ queryKey: ['discovery'] })
      if (run) onStarted()
      else onClose()
    },
  })
  const error = save.error
  // Addresses of the internet: only the owner may have them scanned.
  const asks = error instanceof ApiError && 'own_public' in error.fields
  const ready = rangesIn(d.ranges).length > 0 && policy !== ''
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={scan ? `Change ${scan.name}` : 'Scan subnets'}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button busy={save.isPending && !save.variables} disabled={!ready || save.isPending} onClick={() => save.mutate(false)}>
            Save
          </Button>
          <Button variant="primary" busy={save.isPending && save.variables} disabled={!ready || save.isPending} onClick={() => save.mutate(true)}>
            Save and start
          </Button>
        </>
      }
    >
      <div className="grid gap-4 sm:grid-cols-2">
        <Area label="Subnets and ranges" required rows={4} value={d.ranges} onChange={(ranges) => set({ ranges })} placeholder={'10.20.50.0/24\n10.20.51.10-10.20.51.200'} error={fieldError(error, 'ranges')} />
        <Area label="Except" rows={4} value={d.exclusions} onChange={(exclusions) => set({ exclusions })} placeholder="10.20.50.1" error={fieldError(error, 'exclusions')} />
        {(asks || d.own_public) && (
          <div className="sm:col-span-2">
            <Checkbox label="These addresses of the internet are mine, or I may scan them" checked={d.own_public} onChange={(e) => set({ own_public: e.target.checked })} />
          </div>
        )}
        <TextInput label="Name" value={d.name} maxLength={100} onChange={(e) => set({ name: e.target.value })} placeholder={rangesIn(d.ranges).slice(0, 2).join(', ') || 'Nightly: all offices'} error={fieldError(error, 'name')} />
        <Select label="Detection policy" value={policy} onChange={(e) => set({ policy: e.target.value })} options={(policies.data?.policies ?? []).map((p) => ({ value: String(p.id), label: p.name }))} error={fieldError(error, 'policy_id')} />
        <fieldset className="sm:col-span-2">
          <legend className="mb-1.5 text-sm font-medium">Credentials to try</legend>
          {choices.data?.length === 0 && <p className="text-sm text-muted">There are none yet, so devices are not asked over SNMP.</p>}
          <div className="grid max-h-32 gap-2 overflow-y-auto sm:grid-cols-2">
            {choices.data?.map((c) => (
              <Checkbox
                key={c.id}
                label={`${c.name} (${kindLabel(c.kind)})`}
                checked={d.credential_ids.includes(c.id)}
                onChange={(e) => set({ credential_ids: e.target.checked ? [...d.credential_ids, c.id] : d.credential_ids.filter((x) => x !== c.id) })}
              />
            ))}
          </div>
          {fieldError(error, 'credential_ids') && <p className="mt-1.5 text-sm text-crit">{fieldError(error, 'credential_ids')}</p>}
        </fieldset>
        <div className="grid gap-4 sm:col-span-2 sm:grid-cols-3">
          <Select
            label="Run"
            value={d.repeat}
            onChange={(e) => set({ repeat: e.target.value as Draft['repeat'] })}
            options={[
              { value: '', label: 'Only when started' },
              { value: 'daily', label: 'Every day' },
              { value: 'weekly', label: 'Every week' },
              { value: 'hours', label: 'Every few hours' },
            ]}
            error={fieldError(error, 'repeat')}
          />
          {d.repeat === 'weekly' && <Select label="On" value={d.weekday} onChange={(e) => set({ weekday: e.target.value })} options={DAYS.map((label, n) => ({ value: String(n + 1), label }))} />}
          {(d.repeat === 'daily' || d.repeat === 'weekly') && <TextInput label="At" type="time" value={d.at_time} onChange={(e) => set({ at_time: e.target.value })} error={fieldError(error, 'at_time')} />}
          {d.repeat === 'hours' && <TextInput label="Hours between" type="number" min={1} max={168} value={d.every_hours} onChange={(e) => set({ every_hours: e.target.value })} error={fieldError(error, 'every_hours')} />}
        </div>
        <details className="rounded-lg border border-line px-4 py-3 sm:col-span-2">
          <summary className="cursor-pointer text-sm font-medium">Advanced</summary>
          <div className="mt-4 grid gap-4 sm:grid-cols-3">
            <Select
              label="How"
              value={d.method}
              onChange={(e) => set({ method: e.target.value as Draft['method'] })}
              options={[
                { value: 'every', label: 'Every address' },
                { value: 'neighbors', label: 'From neighbor to neighbor' },
              ]}
              help={d.method === 'neighbors' ? 'Starts with what your devices know (LLDP, CDP, ARP).' : undefined}
            />
            <Select label="Folder for devices in no site" value={d.folder} onChange={(e) => set({ folder: e.target.value })} options={[{ value: '', label: 'All hosts' }, ...(folders.data ?? []).filter((f) => f.id !== 1).map((f) => ({ value: String(f.id), label: folderPath(f) }))]} error={fieldError(error, 'folder_id')} />
            <TextInput label="Packets a second" type="number" value={d.rate} onChange={(e) => set({ rate: e.target.value })} error={fieldError(error, 'rate')} />
          </div>
        </details>
        <div className="sm:col-span-2">
          <FormError error={error} shown={SHOWN} />
        </div>
      </div>
    </Modal>
  )
}
