import { useTagGroups } from '../inventory/queries'
import { Button, Popover, Select } from '../ui'

/** Hosts with these tags. `value` is choice ids with commas. */
export function TagFilter({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const picked = value ? value.split(',') : []
  return (
    <Popover label={picked.length > 0 ? `Tags: ${picked.length}` : 'Tags: any'} title="Filter by tag" align="left">
      {() => (
        <div className="space-y-3">
          <TagSelects value={value} onChange={onChange} />
          {picked.length > 0 && (
            <Button size="sm" onClick={() => onChange('')}>
              Clear tags
            </Button>
          )}
        </div>
      )}
    </Popover>
  )
}

/** One box for each tag group, for a panel that holds more. `without` is a
 * built-in group that the panel already has under another name; it is still
 * there while one of its tags is chosen. */
export function TagSelects({ value, onChange, without }: { value: string; onChange: (v: string) => void; without?: string }) {
  const groups = useTagGroups()
  const picked = value ? value.split(',') : []
  return groups.data?.map((g) => {
    const ids = g.choices.map((c) => String(c.id))
    const chosen = picked.find((p) => ids.includes(p)) ?? ''
    if (g.built_in !== null && g.built_in === without && !chosen) return null
    return (
      <Select
        key={g.id}
        label={g.name}
        value={chosen}
        onChange={(e) => onChange([...picked.filter((p) => !ids.includes(p)), e.target.value].filter(Boolean).join(','))}
        options={[{ value: '', label: 'Any' }, ...g.choices.map((c) => ({ value: String(c.id), label: c.name }))]}
      />
    )
  })
}
