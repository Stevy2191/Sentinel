import { useHostKinds } from '../host/host-kinds-list'
import { AWAY } from '../host/whereabouts'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, Popover, Select } from '../ui'
import { TagSelects } from './TagFilter'

export type HostFilters = Record<'state' | 'kind' | 'folder_id' | 'tag' | 'away', string>

interface HostFilterPanelProps {
  value: HostFilters
  states: Array<{ value: string; label: string }>
  onChange: (change: Partial<HostFilters>) => void
}

/** Everything the hosts can be filtered by, behind one button that says how
 * many are set. */
export function HostFilterPanel({ value, states, onChange }: HostFilterPanelProps) {
  const kinds = useHostKinds().data ?? []
  const sites = useFolders().data?.filter((f) => f.site) ?? []
  const on = [value.state, value.kind, value.folder_id, value.away, ...value.tag.split(',')].filter(Boolean).length
  const box = (key: 'state' | 'kind' | 'folder_id' | 'away', label: string, options: Array<{ value: string; label: string }>) => {
    const at = value[key]
    const known = !at || options.some((o) => o.value === at)
    return <Select label={label} value={at} onChange={(e) => onChange({ [key]: e.target.value })} options={[{ value: '', label: 'Any' }, ...options, ...(known ? [] : [{ value: at, label: 'Other' }])]} />
  }
  return (
    <Popover
      label={
        <span className="flex items-center gap-2">
          Filters
          {on > 0 && <span className="rounded-full bg-primary px-1.5 text-xs tabular-nums leading-5 text-on-primary">{on}</span>}
        </span>
      }
      title="Filter the hosts"
    >
      {() => (
        <div className="space-y-3">
          {box('state', 'State', states.map((s) => ({ ...s, label: s.label.charAt(0).toUpperCase() + s.label.slice(1) })))}
          {box('kind', 'Kind', kinds.map((k) => ({ value: k.name, label: `${k.name} (${k.hosts.toLocaleString('en-US')})` })))}
          {box('folder_id', 'Site', sites.map((f) => ({ value: String(f.id), label: folderPath(f) })))}
          {box('away', 'Running at', AWAY)}
          {/* A host's Role is its kind. */}
          <TagSelects value={value.tag} onChange={(tag) => onChange({ tag })} without="role" />
          {on > 0 && (
            <Button size="sm" onClick={() => onChange({ state: '', kind: '', folder_id: '', tag: '', away: '' })}>
              Clear filters
            </Button>
          )}
        </div>
      )}
    </Popover>
  )
}
