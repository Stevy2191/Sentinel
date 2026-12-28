import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { Time } from '../time/Time'
import { Button, Checkbox, Select, useToast } from '../ui'
import { mapKey, viewQuery, viewRequest, type MapView, type NetworkMap } from './map'

const FOLDS = [3, 6, 12].map((n) => ({ value: String(n), label: `${n} devices` }))
const LABELS = [
  { value: 'on', label: 'Name, and what is on it' },
  { value: 'address', label: 'Name and address' },
]

/** What the map shows; tidying up changes it for everyone. */
export function MapSettings({ map, view, onChange }: { map: NetworkMap; view: MapView; onChange: (view: Partial<MapView>) => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const tidy = useMutation({
    mutationFn: (undo: boolean) => (undo ? api<NetworkMap>('DELETE', `/maps/${map.id}/tidy?${viewQuery(view)}`) : api<NetworkMap>('POST', `/maps/${map.id}/tidy`, viewRequest(view))),
    onSuccess: (m) => client.setQueryData(mapKey(map.id, view), m),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not change the map', detail: e.message }),
  })
  return (
    <div className="grid gap-4 p-1">
      <fieldset className="grid content-start gap-2.5">
        <legend className="mb-2 text-sm font-medium">Show</legend>
        <Checkbox label="Access switches" checked={view.access} onChange={(e) => onChange({ access: e.target.checked })} />
        <Checkbox label="Access points" checked={view.access_points} onChange={(e) => onChange({ access_points: e.target.checked })} />
        <Checkbox label="Servers and hypervisors" checked={view.servers} onChange={(e) => onChange({ servers: e.target.checked })} />
      </fieldset>
      <Select label="Collapse a group when it has more than" options={FOLDS} value={String(view.fold)} onChange={(e) => onChange({ fold: Number(e.target.value) })} />
      <Select label="Device labels" options={LABELS} value={view.addresses ? 'address' : 'on'} onChange={(e) => onChange({ addresses: e.target.value === 'address' })} />
      {map.can_edit && (
        <div className="flex flex-wrap items-center gap-3 border-t border-line/60 pt-4 text-sm">
          <Button size="sm" busy={tidy.isPending && !tidy.variables} disabled={tidy.isPending} title="Lays everything out again, for everyone" onClick={() => tidy.mutate(false)}>
            Tidy up
          </Button>
          {map.tidied && (
            <>
              <Button size="sm" busy={tidy.isPending && tidy.variables} disabled={tidy.isPending} onClick={() => tidy.mutate(true)}>
                Undo
              </Button>
              <span className="text-muted">
                Tidied up <Time at={map.tidied.at} style="relative" /> by {map.tidied.by}
              </span>
            </>
          )}
        </div>
      )}
    </div>
  )
}
