import { useState } from 'react'
import { HOST_KINDS, isDevice, type HostKind } from '../host/host-kinds'
import { folderPath, useFolders } from '../inventory/queries'
import { FormError } from '../feedback/FormError'
import { Button, Checkbox, Modal, Select, TextInput } from '../ui'
import type { FoundCheck } from './discovery'

export interface Reviewed {
  name: string
  kind: HostKind
  folder: number
  /** Names of the chosen checks. */
  checks: string[]
}

interface ReviewDialogProps {
  title: string
  /** What the device says of itself. */
  facts: Array<[label: string, value: string | null]>
  start: Reviewed
  checks: FoundCheck[]
  action: string
  busy?: boolean
  error?: unknown
  onSave: (r: Reviewed) => void
  onClose: () => void
}

/** One device before it is a host: its name, its place and its checks. */
export function ReviewDialog({ title, facts, start, checks, action, busy, error, onSave, onClose }: ReviewDialogProps) {
  const folders = useFolders()
  const [r, setR] = useState(start)
  const chosen = new Set(r.checks)
  const said = facts.filter((f): f is [string, string] => !!f[1])
  return (
    <Modal
      open
      onClose={onClose}
      title={title}
      size="lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy} disabled={!r.name.trim()} onClick={() => onSave({ ...r, name: r.name.trim() })}>
            {action}
          </Button>
        </>
      }
    >
      <div className="space-y-5">
        <div className="grid gap-4 sm:grid-cols-3">
          <TextInput label="Name" required value={r.name} onChange={(e) => setR({ ...r, name: e.target.value })} />
          <Select label="Type" value={r.kind} onChange={(e) => setR({ ...r, kind: e.target.value as HostKind })} options={HOST_KINDS.filter((k) => isDevice(k.kind)).map((k) => ({ value: k.kind, label: k.title }))} />
          <Select label="Folder" value={String(r.folder)} onChange={(e) => setR({ ...r, folder: Number(e.target.value) })} options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))} />
        </div>
        {said.length > 0 && (
          <dl className="grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2">
            {said.map(([label, value]) => (
              <div key={label} className="flex min-w-0 gap-3">
                <dt className="w-28 shrink-0 text-muted">{label}</dt>
                <dd className="min-w-0 break-words">{value}</dd>
              </div>
            ))}
          </dl>
        )}
        <fieldset>
          <legend className="mb-2 text-sm font-semibold">Will monitor</legend>
          <div className="grid max-h-64 gap-2 overflow-y-auto sm:grid-cols-2">
            {checks.map((c) => (
              <Checkbox key={c.name} label={c.name} checked={chosen.has(c.name)} onChange={(e) => setR({ ...r, checks: checks.map((x) => x.name).filter((n) => (n === c.name ? e.target.checked : chosen.has(n))) })} />
            ))}
            {checks.length === 0 && <p className="text-sm text-muted">Only whether it is up.</p>}
          </div>
        </fieldset>
        <FormError error={error} />
      </div>
    </Modal>
  )
}
