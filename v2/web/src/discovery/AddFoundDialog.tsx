import { memo, useCallback, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { FolderPicker } from '../folders/FolderPicker'
import { HOST_KINDS, isDevice, type HostKind } from '../host/host-kinds'
import type { EffectiveSetting } from '../host/settings-source'
import { parseLabels } from '../inventory/labels'
import { useFolders, useTagGroups, type Folder } from '../inventory/queries'
import { SettingField } from '../inventory/SettingDialog'
import { Picker } from '../list/Picker'
import { Button, Checkbox, Modal, STICKY_HEAD, Select, TextInput, cx } from '../ui'
import { NOTHING, OFFERED_SETTINGS, common, draftOf, firstValue, sameNames, toWish, unfilled, type Draft, type Shared } from './add-options'
import { checkSorts, withoutSort } from './check-sorts'
import { CheckSorts } from './CheckSorts'
import { count, whatText, type AddReply, type Found, type Wish } from './discovery'
import { FactList } from './FactList'

interface Option {
  value: string
  label: string
}

const KINDS: Option[] = HOST_KINDS.filter((k) => isDevice(k.kind)).map((k) => ({ value: k.kind, label: k.title }))
const MIXED = ''
const FIELD = 'h-9 w-full min-w-0 rounded-md border border-line bg-bg px-2.5 text-sm aria-[invalid=true]:border-crit'

interface AddFoundDialogProps {
  devices: Found[]
  /** Why some of them were refused before. */
  errors: ReadonlyMap<number, string>
  busy: boolean
  /** Null when nothing could be sent; it was said then. */
  onAdd: (wishes: Wish[]) => Promise<AddReply | null>
  onClose: () => void
}

/** Found devices before they are hosts: all that would otherwise be set on
 * each host afterward. For one, or for many at once. */
export function AddFoundDialog({ devices, errors, busy, onAdd, onClose }: AddFoundDialogProps) {
  const folders = useFolders()
  const [drafts, setDrafts] = useState<Draft[]>(() => devices.map((f) => draftOf(f, errors.get(f.id))))
  const [shared, setShared] = useState<Shared>(NOTHING)
  const change = useCallback((id: number, part: Partial<Draft>) => setDrafts((all) => all.map((d) => (d.found.id === id ? { ...d, ...part, error: null } : d))), [])
  const leaveOut = useCallback((id: number) => setDrafts((all) => all.filter((d) => d.found.id !== id)), [])
  const all = (part: Partial<Draft>) => setDrafts((now) => now.map((d) => ({ ...d, ...part })))
  const folder = common(drafts.map((d) => d.folder))
  const [one] = drafts
  // One that is left of many stays in the table.
  const single = devices.length === 1 ? one : undefined
  const twice = sameNames(drafts)
  const missing = unfilled(shared.settings)
  const ready = drafts.length > 0 && twice.size === 0 && missing.length === 0 && !parseLabels(shared.labels).error && drafts.every((d) => d.name.trim())
  const save = async () => {
    const r = await onAdd(drafts.map((d) => toWish(d, shared)))
    if (!r) return
    if (r.failed.length === 0) return onClose()
    // Those that are in go; the others say why, and can be added again.
    const why = new Map(r.failed.map((f) => [f.id, f.error]))
    setDrafts((now) => now.filter((d) => why.has(d.found.id)).map((d) => ({ ...d, error: why.get(d.found.id) ?? null })))
  }
  const offered = drafts.map((d) => ({ checks: d.found.checks, without: d.without }))
  return (
    <Modal
      open
      onClose={onClose}
      size={single ? 'lg' : 'xl'}
      title={single ? `Add ${single.found.address}` : `Add ${count(drafts.length, 'host')}`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy} disabled={!ready} onClick={() => void save()}>
            Add {count(drafts.length, 'host')}
          </Button>
        </>
      }
    >
      <div className="space-y-6">
        {single ? (
          <>
            <div className="grid gap-4 sm:grid-cols-3">
              <TextInput label="Name" required value={single.name} onChange={(e) => change(single.found.id, { name: e.target.value })} />
              <Select label="Type" value={single.kind} onChange={(e) => change(single.found.id, { kind: e.target.value as HostKind })} options={KINDS} />
              <FolderPicker folders={folders.data} value={String(single.folder)} onChange={(v) => change(single.found.id, { folder: Number(v) })} />
            </div>
            <FactList facts={factsOf(single.found)} />
          </>
        ) : (
          <>
            <div className="grid gap-4 sm:grid-cols-2">
              <FolderPicker folders={folders.data} label="Folder for all" siteLabel="Site for all" none={folder === null ? 'Different folders' : undefined} value={String(folder ?? MIXED)} onChange={(v) => v !== MIXED && all({ folder: Number(v) })} />
              <ForAll label="Type for all" value={common(drafts.map((d) => d.kind))} mixed="Different types" options={KINDS} onChange={(v) => all({ kind: v as HostKind })} />
            </div>
            <div className="max-h-80 overflow-auto">
              <table className="w-full text-sm" aria-label="Hosts to add">
                <thead className={STICKY_HEAD}>
                  <tr>
                    <th className="py-2 pr-3 font-medium">Name</th>
                    <th className="py-2 pr-3 font-medium">Address</th>
                    <th className="py-2 pr-3 font-medium">Folder</th>
                    <th className="py-2 pr-3 font-medium">Type</th>
                    <th className="w-8">
                      <span className="sr-only">Leave out</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {drafts.map((d) => (
                    <DraftRow key={d.found.id} draft={d} twice={twice.has(d.name.trim().toLowerCase())} folders={folders.data} onChange={change} onLeaveOut={leaveOut} />
                  ))}
                </tbody>
              </table>
            </div>
          </>
        )}
        <SharedOptions value={shared} onChange={setShared} folder={folder ?? undefined} />
        <fieldset>
          <legend className="mb-2 text-sm font-semibold">Will monitor</legend>
          {offered.every((o) => o.checks.length === 0) ? (
            <p className="text-sm text-muted">Only whether it is up.</p>
          ) : single ? (
            <div className="grid max-h-64 gap-2 overflow-y-auto sm:grid-cols-2">
              {single.found.checks.map((c) => (
                <Checkbox key={c.name} label={c.name} checked={!single.without.includes(c.name)} onChange={(e) => change(single.found.id, { without: e.target.checked ? single.without.filter((n) => n !== c.name) : [...single.without, c.name] })} />
              ))}
            </div>
          ) : (
            <CheckSorts sorts={checkSorts(offered)} of={drafts.length} onChange={(key, on) => setDrafts((now) => now.map((d) => ({ ...d, without: withoutSort({ checks: d.found.checks, without: d.without }, key, on) })))} />
          )}
        </fieldset>
        <FormError error={single?.error ? new Error(single.error) : folders.error} />
      </div>
    </Modal>
  )
}

const factsOf = (f: Found): Array<[string, string | null]> => [
  ['It says it is', whatText(f)],
  ['DNS name', f.dns_name],
  ['Windows name', f.netbios],
  ['MAC address', f.mac && `${f.mac}${f.maker ? ` (${f.maker})` : ''}`],
  ['Also at', f.addresses.join(', ')],
  ['Serial number', f.facts.serial],
  ['Location', f.facts.location],
  ['SNMP', f.snmp],
  ['Web page', f.web],
  ['SSH', f.ssh],
  ['Credential', f.credential?.name ?? null],
]

/** One choice for every row; it says so when they differ. */
function ForAll({ label, value, mixed, options, onChange }: { label: string; value: string | null; mixed: string; options: Option[]; onChange: (value: string) => void }) {
  return <Select label={label} value={value ?? MIXED} onChange={(e) => e.target.value !== MIXED && onChange(e.target.value)} options={value === null ? [{ value: MIXED, label: mixed }, ...options] : options} />
}

interface DraftRowProps {
  draft: Draft
  twice: boolean
  folders: Folder[] | undefined
  onChange: (id: number, part: Partial<Draft>) => void
  onLeaveOut: (id: number) => void
}

/** Kept as it is while others change: there can be hundreds. */
const DraftRow = memo(function DraftRow({ draft: d, twice, folders, onChange, onLeaveOut }: DraftRowProps) {
  const { id, address } = d.found
  const problem = d.error ?? (twice ? 'Another host in the list has this name.' : null)
  const what = whatText(d.found)
  return (
    <tr className="border-b border-line/60 align-top last:border-0">
      <td className="py-1.5 pr-3">
        <input aria-label={`Name of ${address}`} aria-invalid={!!problem || !d.name.trim()} className={cx(FIELD, 'min-w-36')} value={d.name} onChange={(e) => onChange(id, { name: e.target.value })} />
        {problem && <p className="mt-1 text-xs text-crit">{problem}</p>}
      </td>
      <td className="py-1.5 pr-3">
        <span className="block font-mono leading-5">{address}</span>
        {what && <span className="block text-xs text-muted">{what}</span>}
      </td>
      <td className="py-1.5 pr-3">
        <FolderPicker folders={folders} bare={FIELD} label={`Folder of ${address}`} siteLabel={`Site of ${address}`} value={String(d.folder)} onChange={(v) => onChange(id, { folder: Number(v) })} />
      </td>
      <td className="py-1.5 pr-3">
        <RowSelect label={`Type of ${address}`} value={d.kind} options={KINDS} onChange={(v) => onChange(id, { kind: v as HostKind })} />
      </td>
      <td className="py-3 text-right">
        <button type="button" aria-label={`Leave out ${address}`} title="Leave out" className="text-muted hover:text-fg" onClick={() => onLeaveOut(id)}>
          ✕
        </button>
      </td>
    </tr>
  )
})

function RowSelect({ label, value, options, onChange }: { label: string; value: string; options: Option[]; onChange: (value: string) => void }) {
  return (
    <select aria-label={label} className={cx(FIELD, 'min-w-36')} value={value} onChange={(e) => onChange(e.target.value)}>
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </select>
  )
}

/** Tags, settings, labels and parents: the same for all that are added. */
function SharedOptions({ value, onChange, folder }: { value: Shared; onChange: (value: Shared) => void; folder: number | undefined }) {
  const groups = useTagGroups()
  // What a setting starts with. In different folders there is no one value.
  const inherited = useQuery({ enabled: folder !== undefined, queryKey: ['folder', folder, 'settings'], queryFn: ({ signal }) => api<EffectiveSetting[]>('GET', `/folders/${folder}/settings`, undefined, signal) }).data
  const set = (part: Partial<Shared>) => onChange({ ...value, ...part })
  const chosen = OFFERED_SETTINGS.filter((s) => s.key in value.settings)
  const without = (key: string) => Object.fromEntries(Object.entries(value.settings).filter(([k]) => k !== key))
  return (
    <>
      {!!groups.data?.length && (
        <fieldset>
          <legend className="mb-2 text-sm font-semibold">Tags</legend>
          <div className="grid gap-3 sm:grid-cols-3">
            {groups.data.map((g) => (
              <Select key={g.id} label={g.name} value={value.tags[g.id] ?? ''} onChange={(e) => set({ tags: { ...value.tags, [g.id]: e.target.value } })} options={[{ value: '', label: 'Folder or automatic' }, ...g.choices.map((c) => ({ value: String(c.id), label: c.name }))]} />
            ))}
          </div>
        </fieldset>
      )}
      <fieldset>
        <legend className="mb-2 text-sm font-semibold">Settings</legend>
        <div className="space-y-3">
          {chosen.map((def) => (
            <div key={def.key} className="flex items-start gap-3">
              <div className="min-w-0 flex-1">
                <SettingField def={def} required value={value.settings[def.key] ?? ''} onChange={(text) => set({ settings: { ...value.settings, [def.key]: text } })} at={{ folder }} />
              </div>
              <button type="button" aria-label={`Do not set ${def.name}`} title="Take it from the folder" className="mt-8 text-muted hover:text-fg" onClick={() => set({ settings: without(def.key) })}>
                ✕
              </button>
            </div>
          ))}
          <select
            aria-label="Add a setting"
            className="h-10 w-full rounded-md border border-line bg-bg px-3 text-sm sm:max-w-xs"
            value=""
            onChange={(e) => {
              const def = OFFERED_SETTINGS.find((s) => s.key === e.target.value)
              if (def) set({ settings: { ...value.settings, [def.key]: firstValue(def, inherited?.find((s) => s.key === def.key)?.value) } })
            }}
          >
            <option value="">{chosen.length ? 'Add another setting' : 'As the folder says. Add a setting'}</option>
            {OFFERED_SETTINGS.filter((s) => !chosen.includes(s)).map((s) => (
              <option key={s.key} value={s.key}>
                {s.name}
              </option>
            ))}
          </select>
        </div>
      </fieldset>
      <details className="rounded-lg border border-line px-4 py-3">
        <summary className="cursor-pointer text-sm font-medium">Labels and place in the network</summary>
        <div className="mt-4 space-y-4">
          <TextInput label="Labels as key:value, separated by commas" placeholder="rack:A1, app:dns" value={value.labels} onChange={(e) => set({ labels: e.target.value })} error={parseLabels(value.labels).error} />
          <div className="space-y-2">
            <p className="text-sm font-medium">Reached through</p>
            <Picker of="hosts" label="Find a host" picked={value.parents} onChange={(parents) => set({ parents })} most={20} />
          </div>
        </div>
      </details>
    </>
  )
}
