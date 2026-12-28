import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { folderPath, useEveryTagGroup, useFolders } from '../inventory/queries'
import { Button } from '../ui'
import type { ConditionDraft } from './rules'

const CONTROL = 'h-10 w-full min-w-0 rounded-md border border-line bg-bg px-3 text-sm'

interface Props {
  number: number
  value: ConditionDraft
  onChange: (value: ConditionDraft) => void
  onRemove: () => void
}

/** One condition: what kind, and which. */
export function ConditionRow({ number, value, onChange, onRemove }: Props) {
  const groups = useQuery({ queryKey: ['host-groups'], queryFn: ({ signal }) => api<Array<{ id: number; name: string }>>('GET', '/host-groups', undefined, signal) })
  const kinds = [
    ['folder', 'Folder'],
    ['tag', 'Tag'],
    ['label', 'Label'],
    // Only once there are some: the rest is enough to start with.
    ...(value.kind === 'host_group' || (groups.data?.length ?? 0) > 0 ? [['host_group', 'Host group']] : []),
  ]
  const set = (v: string) => onChange({ ...value, value: v })
  const which = `Condition ${number}`
  return (
    <div role="group" aria-label={which} className="flex flex-wrap items-center gap-2 sm:flex-nowrap">
      <select aria-label="Kind" value={value.kind} onChange={(e) => onChange({ ...value, kind: e.target.value as ConditionDraft['kind'], value: '' })} className={`${CONTROL} sm:w-36`}>
        {kinds.map(([k, label]) => (
          <option key={k} value={k}>
            {label}
          </option>
        ))}
      </select>
      {value.kind === 'folder' && <FolderPick value={value} onChange={onChange} />}
      {value.kind === 'tag' && <TagPick value={value.value} onChange={set} />}
      {value.kind === 'label' && <input aria-label="Label" required value={value.value} onChange={(e) => set(e.target.value)} placeholder="rack:A1, or just rack for any value" className={CONTROL} />}
      {value.kind === 'host_group' && (
        <Pick label="Host group" value={value.value} onChange={set}>
          {groups.data?.map((g) => (
            <option key={g.id} value={g.id}>
              {g.name}
            </option>
          ))}
        </Pick>
      )}
      <Button size="sm" variant="ghost" aria-label={`Remove condition ${number}`} onClick={onRemove}>
        ✕
      </Button>
    </div>
  )
}

function Pick({ label, value, onChange, children }: { label: string; value: string; onChange: (v: string) => void; children: ReactNode }) {
  return (
    <select aria-label={label} required value={value} onChange={(e) => onChange(e.target.value)} className={CONTROL}>
      <option value="">Pick one…</option>
      {children}
    </select>
  )
}

function FolderPick({ value, onChange }: { value: ConditionDraft; onChange: (v: ConditionDraft) => void }) {
  const folders = useFolders()
  return (
    <>
      <Pick label="Folder" value={value.value} onChange={(v) => onChange({ ...value, value: v })}>
        {folders.data?.map((f) => (
          <option key={f.id} value={f.id}>
            {folderPath(f)}
          </option>
        ))}
      </Pick>
      <label className="flex shrink-0 items-center gap-2 text-sm">
        <input type="checkbox" checked={value.subfolders} onChange={(e) => onChange({ ...value, subfolders: e.target.checked })} className="h-4 w-4 accent-brand" />
        and below it
      </label>
    </>
  )
}

function TagPick({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const groups = useEveryTagGroup()
  return (
    <Pick label="Tag" value={value} onChange={onChange}>
      {groups.data
        ?.filter((g) => g.choices.length > 0 && (!g.hidden || value.startsWith(`${g.id}:`)))
        .map((g) => (
          <optgroup key={g.id} label={g.name}>
            {g.choices.map((c) => (
              <option key={c.id} value={`${g.id}:${c.id}`}>
                {g.name}: {c.name}
              </option>
            ))}
          </optgroup>
        ))}
    </Pick>
  )
}
