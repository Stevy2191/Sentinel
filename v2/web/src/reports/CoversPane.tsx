import { Choose } from '../alerts/Choose'
import { SEVERITIES } from '../host/triggers'
import { folderPath, useEveryTagGroup, useFolders } from '../inventory/queries'
import { Checkbox, Select, TextInput } from '../ui'
import { useHostGroups } from '../users/access'
import { periodKey, periodOf, PERIODS } from './periods'
import type { Covers, Setup } from './types'

interface PaneProps {
  setup: Setup
  onChange: (to: Partial<Setup>) => void
  error: (field: string) => string | undefined
}

/** Which time and which incidents a report is about. */
export function CoversPane({ setup: s, onChange, error }: PaneProps) {
  const folders = useFolders()
  const groups = useHostGroups()
  const tags = useEveryTagGroup()
  const c = s.covers
  const set = (to: Partial<Covers>) => onChange({ covers: { ...c, ...to } })
  const folderRows = folders.data?.map((f) => ({ key: String(f.id), name: folderPath(f), id: f.id }))
  const groupRows = groups.data?.map((g) => ({ key: String(g.id), name: g.name, id: g.id }))
  const tagRows = tags.data?.flatMap((g) => g.choices.map((x) => ({ key: `${g.id}:${x.id}`, name: `${g.name}: ${x.name}`, ids: [g.id, x.id] as [number, number] })))
  const key = periodKey(s.period)
  return (
    <div className="space-y-5">
      <div className="space-y-3">
        <Select label="Time" value={key} onChange={(e) => onChange({ period: periodOf(e.target.value, s.period) })} options={PERIODS} />
        {'days' in s.period && <TextInput label="Days" type="number" min={1} max={731} required value={s.period.days} onChange={(e) => onChange({ period: { days: Number(e.target.value) } })} error={error('period')} />}
        {'from' in s.period && (
          <div className="grid grid-cols-2 gap-3">
            <TextInput label="First day" type="date" required value={s.period.from} onChange={(e) => onChange({ period: { from: e.target.value, to: 'to' in s.period ? s.period.to : '' } })} error={error('period')} />
            <TextInput label="Last day" type="date" required value={s.period.to} onChange={(e) => onChange({ period: { from: 'from' in s.period ? s.period.from : '', to: e.target.value } })} />
          </div>
        )}
        <Checkbox label="Compare with the period before" checked={s.compare} onChange={(e) => onChange({ compare: e.target.checked })} />
      </div>
      <fieldset className="space-y-3">
        <legend className="mb-2 text-sm font-medium">Where</legend>
        <Row name="Sites and folders">
          <Choose title="Sites and folders" none="All" picked={folderRows?.filter((f) => c.folders.includes(f.id)) ?? []} rows={folderRows} error={folders.error} onChange={(p) => set({ folders: p.map((x) => x.id) })} />
        </Row>
        <Row name="Host groups">
          <Choose title="Host groups" none="All" picked={groupRows?.filter((g) => c.groups.includes(g.id)) ?? []} rows={groupRows} error={groups.error} onChange={(p) => set({ groups: p.map((x) => x.id) })} />
        </Row>
        <Row name="Tags">
          <Choose title="Tags" none="All" picked={tagRows?.filter((t) => c.tags.some(([g, x]) => g === t.ids[0] && x === t.ids[1])) ?? []} rows={tagRows} error={tags.error} onChange={(p) => set({ tags: p.map((x) => x.ids) })} />
        </Row>
      </fieldset>
      <fieldset className="space-y-3">
        <legend className="mb-2 text-sm font-medium">What counts as an incident</legend>
        <div className="grid grid-cols-2 gap-3">
          <Select label="Severity" value={c.severity} onChange={(e) => set({ severity: e.target.value })} options={SEVERITIES.map((x, n) => ({ value: x.value, label: n === 0 ? 'All' : n === SEVERITIES.length - 1 ? x.label : `${x.label} and up` }))} />
          <TextInput label="Lasted at least (min)" type="number" min={0} max={10080} value={c.minutes} onChange={(e) => set({ minutes: Number(e.target.value) })} error={error('minutes')} />
        </div>
        <Checkbox label="Only what was down" checked={c.only_down} onChange={(e) => set({ only_down: e.target.checked })} />
        <Checkbox label="Outside services" checked={c.outside} onChange={(e) => set({ outside: e.target.checked })} />
        <Checkbox label="During planned downtime" checked={c.downtime} onChange={(e) => set({ downtime: e.target.checked })} />
      </fieldset>
    </div>
  )
}

function Row({ name, children }: { name: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
      <span>{name}</span>
      {children}
    </div>
  )
}
