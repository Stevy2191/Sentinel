import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { Button, Modal, Select, TextInput } from '../ui'
import { parseLabels } from './labels'
import { folderPath, useFolders, useTagGroups } from './queries'
import { SettingField } from './SettingDialog'
import { SETTINGS, parseSetting, settingName } from './settings'

interface BulkResult {
  preview_id: string
  hosts: Array<{ host_id: number; name: string; changes: Array<{ field: string; before: string | null; after: string | null }> }>
  changed: number
  unchanged: number
}

const KEEP = ''
const CLEAR = 'clear'
/** Settings with a control of their own, label and all. */
const WHOLE = new Set(['runbook', 'credentials', 'yes_no', 'choice'])

interface BulkEditDialogProps {
  hosts: number[]
  onClose: () => void
  onDone: (changed: number) => void
}

/** Changes many hosts at once: pick what, look at the effect, apply exactly that. */
export function BulkEditDialog({ hosts, onClose, onDone }: BulkEditDialogProps) {
  const client = useQueryClient()
  const folders = useFolders()
  const groups = useTagGroups()
  const [folder, setFolder] = useState(KEEP)
  const [tags, setTags] = useState<Record<number, string>>({})
  const [labels, setLabels] = useState('')
  const [remove, setRemove] = useState('')
  const [setting, setSetting] = useState(KEEP)
  const [mode, setMode] = useState<'set' | 'inherit'>('set')
  const [value, setValue] = useState('')

  const parsed = parseLabels(labels)
  const def = SETTINGS.find((s) => s.key === setting)
  const edit = {
    host_ids: hosts,
    folder_id: folder ? Number(folder) : null,
    tags: Object.entries(tags)
      .filter(([, v]) => v !== KEEP)
      .map(([g, v]) => ({ group_id: Number(g), choice_id: v === CLEAR ? null : Number(v) })),
    set_labels: parsed.labels,
    remove_labels: remove.split(',').map((k) => k.trim()).filter(Boolean),
    settings: def ? [{ key: def.key, value: mode === 'inherit' ? null : parseSetting(def, value) }] : [],
  }
  const nothing = !edit.folder_id && edit.tags.length + edit.set_labels.length + edit.remove_labels.length + edit.settings.length === 0

  const preview = useMutation({ mutationFn: () => api<BulkResult>('POST', '/hosts/bulk/preview', edit) })
  const apply = useMutation({
    mutationFn: ({ later }: { later?: boolean }) => api<BulkResult>('POST', '/hosts/bulk/apply', { ...edit, preview_id: preview.data?.preview_id }, undefined, later ? 'later' : undefined),
    onSuccess: async (r) => {
      onDone(r.changed)
      await client.invalidateQueries()
    },
  })
  const shown = preview.data
  const many = `${hosts.length} ${hosts.length === 1 ? 'host' : 'hosts'}`

  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={shown ? 'Check what changes' : `Change ${many}`}
      description={shown ? `${shown.changed} of ${many} change. Nothing has changed yet.` : 'Only what you fill in changes. You see the effect before anything happens.'}
      footer={
        shown ? (
          <>
            <Button
              onClick={() => {
                preview.reset()
                apply.reset()
              }}
            >
              Back
            </Button>
            {apply.isError ? (
              <Button variant="primary" busy={preview.isPending} onClick={() => preview.mutate(undefined, { onSuccess: () => apply.reset() })}>
                Preview again
              </Button>
            ) : (
              <>
                <Button disabled={shown.changed === 0 || apply.isPending} onClick={() => apply.mutate({ later: true })}>
                  Later, with other changes
                </Button>
                <Button variant="primary" disabled={shown.changed === 0} busy={apply.isPending} onClick={() => apply.mutate({})}>
                  Apply
                </Button>
              </>
            )}
          </>
        ) : (
          <>
            <Button onClick={onClose}>Cancel</Button>
            <Button type="submit" form="bulk-edit" variant="primary" disabled={nothing || Boolean(parsed.error)} busy={preview.isPending}>
              Preview
            </Button>
          </>
        )
      }
    >
      {shown ? (
        <div className="space-y-4">
          <FormError error={apply.error ?? preview.error} />
          {shown.unchanged > 0 && <p className="text-sm text-muted">{shown.unchanged} already as you asked.</p>}
          <ul className="space-y-3">
            {shown.hosts.map((h) => (
              <li key={h.host_id} className="rounded-md border border-line p-3 text-sm">
                <p className="font-medium">{h.name}</p>
                <ul className="mt-1 space-y-1">
                  {h.changes.map((c) => (
                    <li key={c.field} className="break-words">
                      <span className="text-muted">{c.field.startsWith('Setting: ') ? settingName(c.field.slice(9)) : c.field}:</span> {c.before ?? 'nothing'}{' '}
                      <span aria-label="becomes">→</span> <span className="font-medium">{c.after ?? 'nothing'}</span>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
        </div>
      ) : (
        <form
          id="bulk-edit"
          className="space-y-5"
          onSubmit={(e) => {
            e.preventDefault()
            if (!nothing && !parsed.error) preview.mutate()
          }}
        >
          <FormError error={preview.error} />
          <Select
            label="Move to folder"
            value={folder}
            onChange={(e) => setFolder(e.target.value)}
            options={[{ value: KEEP, label: 'Leave where they are' }, ...(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))]}
          />
          <fieldset>
            <legend className="mb-2 text-sm font-semibold">Tags</legend>
            <div className="grid gap-3 sm:grid-cols-2">
              {groups.data?.map((g) => (
                <Select
                  key={g.id}
                  label={g.name}
                  value={tags[g.id] ?? KEEP}
                  onChange={(e) => setTags((t) => ({ ...t, [g.id]: e.target.value }))}
                  options={[
                    { value: KEEP, label: 'Leave as is' },
                    { value: CLEAR, label: 'Clear (take it from the folder)' },
                    ...g.choices.map((c) => ({ value: String(c.id), label: c.name })),
                  ]}
                />
              ))}
            </div>
          </fieldset>
          <div className="grid gap-3 sm:grid-cols-2">
            <TextInput label="Set labels" placeholder="rack:A1, owner:network" value={labels} onChange={(e) => setLabels(e.target.value)} error={parsed.error} />
            <TextInput label="Remove labels" placeholder="rack" value={remove} onChange={(e) => setRemove(e.target.value)} help="Keys, with commas between." />
          </div>
          <div className="grid gap-3 sm:grid-cols-3">
            <Select label="Setting" value={setting} onChange={(e) => setSetting(e.target.value)} options={[{ value: KEEP, label: 'Leave as is' }, ...SETTINGS.filter((s) => s.kind !== 'levels').map((s) => ({ value: s.key, label: s.name }))]} />
            {def && (
              <>
                <Select
                  label="Value"
                  value={mode}
                  onChange={(e) => setMode(e.target.value as 'set' | 'inherit')}
                  options={[
                    { value: 'set', label: 'Set on each host' },
                    { value: 'inherit', label: 'Inherit from the folder or a rule' },
                  ]}
                />
                {mode === 'set' && WHOLE.has(def.kind) && <SettingField def={def} value={value} onChange={setValue} />}
                {mode === 'set' && !WHOLE.has(def.kind) && (
                  <TextInput
                    label={def.kind === 'seconds' ? 'Seconds' : def.name}
                    type={def.kind === 'seconds' || def.kind === 'count' ? 'number' : 'text'}
                    min={def.min}
                    max={def.max}
                    required={def.kind !== 'link'}
                    value={value}
                    onChange={(e) => setValue(e.target.value)}
                    help={def.about}
                  />
                )}
              </>
            )}
          </div>
        </form>
      )}
    </Modal>
  )
}
