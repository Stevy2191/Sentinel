import { useTagGroups } from '../inventory/queries'
import { Button, Popover, Select } from '../ui'

/** Hosts with these tags. `value` is choice ids with commas. */
export function TagFilter({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const groups = useTagGroups()
  const picked = value ? value.split(',') : []
  return (
    <Popover label={picked.length > 0 ? `Tags: ${picked.length}` : 'Tags: any'} title="Filter by tag" align="left">
      {() => (
        <div className="space-y-3">
          {groups.data?.map((g) => {
            const ids = g.choices.map((c) => String(c.id))
            return (
              <Select
                key={g.id}
                label={g.name}
                value={picked.find((p) => ids.includes(p)) ?? ''}
                onChange={(e) => onChange([...picked.filter((p) => !ids.includes(p)), e.target.value].filter(Boolean).join(','))}
                options={[{ value: '', label: 'Any' }, ...g.choices.map((c) => ({ value: String(c.id), label: c.name }))]}
              />
            )
          })}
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
