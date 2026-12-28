import { useQueries } from '@tanstack/react-query'
import { api } from '../api/client'
import { folderPath, useEveryTagGroup, useFolders } from '../inventory/queries'
import type { Severity } from '../host/host'
import { SEVERITIES } from '../host/triggers'
import { useTimePeriods } from '../settings/time-periods'
import { useHostGroups } from '../users/access'
import { emptyCondition, KINDS, letter, type Condition, type ConditionKind } from './actions'
import { Choose, ChooseHosts } from './Choose'
import { andUp } from './media'

const CONTROL = 'h-10 min-w-0 rounded-md border border-line bg-bg px-3 text-sm'

interface Props {
  index: number
  value: Condition
  onChange: (value: Condition) => void
  onRemove: () => void
}

/** One condition: its letter, what it asks, and of what. */
export function ConditionLine({ index, value, onChange, onRemove }: Props) {
  return (
    <li aria-label={`Condition ${letter(index)}`} className="flex flex-wrap items-center gap-2 py-1.5">
      <span aria-hidden className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-raised text-sm font-semibold">
        {letter(index)}
      </span>
      <select aria-label="What" value={value.kind} onChange={(e) => onChange(emptyCondition(e.target.value as ConditionKind))} className={`${CONTROL} w-36`}>
        {KINDS.map((k) => (
          <option key={k.value} value={k.value}>
            {k.label}
          </option>
        ))}
      </select>
      <select aria-label="Is or is not" value={value.not ? 'not' : ''} onChange={(e) => onChange({ ...value, not: e.target.value === 'not' })} className={CONTROL}>
        <option value="">{value.kind === 'problem' ? 'has' : 'is'}</option>
        <option value="not">{value.kind === 'problem' ? 'has not' : 'is not'}</option>
      </select>
      <Which value={value} onChange={onChange} />
      <button type="button" aria-label={`Remove condition ${letter(index)}`} title="Remove" onClick={onRemove} className="ml-auto rounded px-2 py-1 text-muted hover:bg-raised hover:text-fg">
        <span aria-hidden>✕</span>
      </button>
    </li>
  )
}

function Which({ value: c, onChange }: { value: Condition; onChange: (value: Condition) => void }) {
  switch (c.kind) {
    case 'severity':
      return (
        <select aria-label="Severity" value={c.at_least} onChange={(e) => onChange({ ...c, at_least: e.target.value as Severity })} className={CONTROL}>
          {SEVERITIES.map((s) => (
            <option key={s.value} value={s.value}>
              {andUp(s.value)}
            </option>
          ))}
        </select>
      )
    case 'folder':
      return <Folders ids={c.ids} onChange={(ids) => onChange({ ...c, ids })} />
    case 'host_group':
      return <HostGroups ids={c.ids} onChange={(ids) => onChange({ ...c, ids })} />
    case 'host':
      return <Hosts ids={c.ids} onChange={(ids) => onChange({ ...c, ids })} />
    case 'tag':
      return <Tags group={c.group_id} choices={c.choice_ids} onChange={(group_id, choice_ids) => onChange({ ...c, group_id, choice_ids })} />
    case 'service':
      return <input aria-label="Services" required placeholder="Ping, HTTP*" title="Names with commas between them; * stands for anything" value={c.names.join(',')} onChange={(e) => onChange({ ...c, names: e.target.value === '' ? [] : e.target.value.split(',') })} className={`${CONTROL} flex-1`} />
    case 'problem':
      return <input aria-label="Text" required maxLength={200} placeholder="In its name or the check output" value={c.text} onChange={(e) => onChange({ ...c, text: e.target.value })} className={`${CONTROL} flex-1`} />
    case 'time_period':
      return <Periods id={c.id} onChange={(id) => onChange({ ...c, id })} />
  }
}

interface Ids {
  ids: number[]
  onChange: (ids: number[]) => void
}
const row = (id: number, name: string | undefined) => ({ key: String(id), name: name ?? 'Deleted' })
const idsOf = (rows: Array<{ key: string }>) => rows.map((r) => Number(r.key))

function Folders({ ids, onChange }: Ids) {
  const { data, error } = useFolders()
  const rows = data?.map((f) => row(f.id, folderPath(f)))
  return <Choose title="Folders and sites" none="Choose folders" picked={rows ? ids.map((id) => rows.find((r) => r.key === String(id)) ?? row(id, undefined)) : []} onChange={(p) => onChange(idsOf(p))} rows={rows} error={error} />
}

function HostGroups({ ids, onChange }: Ids) {
  const { data, error } = useHostGroups()
  const rows = data?.map((g) => row(g.id, g.name))
  return <Choose title="Host groups" none="Choose host groups" picked={rows ? ids.map((id) => rows.find((r) => r.key === String(id)) ?? row(id, undefined)) : []} onChange={(p) => onChange(idsOf(p))} rows={rows} error={error} />
}

/** The action knows ids only, so each chosen host is asked for its name. */
function Hosts({ ids, onChange }: Ids) {
  const found = useQueries({ queries: ids.map((id) => ({ queryKey: ['host-name', id], queryFn: ({ signal }: { signal: AbortSignal }) => api<{ name: string }>('GET', `/hosts/${id}`, undefined, signal), staleTime: 60_000, retry: false })) })
  const picked = ids.map((id, i) => ({ id, name: found[i]?.data?.name ?? (found[i]?.isError ? 'Deleted' : '…') }))
  return <ChooseHosts picked={picked} onChange={(p) => onChange(p.map((h) => h.id))} />
}

function Tags({ group, choices, onChange }: { group: number; choices: number[]; onChange: (group: number, choices: number[]) => void }) {
  const { data, error } = useEveryTagGroup()
  const groups = data?.filter((g) => g.choices.length > 0 && (!g.hidden || g.id === group))
  const rows = data?.find((g) => g.id === group)?.choices.map((c) => row(c.id, c.name))
  return (
    <>
      <select aria-label="Tag group" required value={group || ''} onChange={(e) => onChange(Number(e.target.value), [])} className={CONTROL}>
        <option value="">Choose a tag</option>
        {groups?.map((g) => (
          <option key={g.id} value={g.id}>
            {g.name}
          </option>
        ))}
      </select>
      {group > 0 && <Choose title="Tags" none="Choose tags" picked={rows ? choices.map((id) => rows.find((r) => r.key === String(id)) ?? row(id, undefined)) : []} onChange={(p) => onChange(group, idsOf(p))} rows={rows} error={error} />}
    </>
  )
}

function Periods({ id, onChange }: { id: number; onChange: (id: number) => void }) {
  const { data } = useTimePeriods()
  return (
    <select aria-label="Time period" required value={id || ''} onChange={(e) => onChange(Number(e.target.value))} className={CONTROL}>
      <option value="">Choose a time period</option>
      {data?.map((p) => (
        <option key={p.id} value={p.id}>
          {p.name}
        </option>
      ))}
    </select>
  )
}
