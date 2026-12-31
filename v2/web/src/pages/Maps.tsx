import { useState } from 'react'
import { Link } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { canEverywhere, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { FolderDialog } from '../folders/FolderDialogs'
import { useFolders, type Folder } from '../inventory/queries'
import { GeoMap, type Place } from '../map/GeoMap'
import { Legend } from '../map/Legend'
import { count, useMapChoices, usePlaces, type MapChoice } from '../map/map'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { TONES } from '../status/states'
import { look, useSurveillance, worst } from '../surveillance/surveillance'
import { Card, Popover, cx, type Column } from '../ui'

const COLUMNS: Column<MapChoice>[] = [
  {
    key: 'name',
    header: 'Map',
    sortValue: (m) => m.name,
    render: (m) => (
      <>
        <Link to={`/map?folder=${m.id}`} className="font-medium text-brand hover:underline">
          {m.name}
        </Link>
        {m.above.length > 0 && <span className="block text-xs text-muted">{m.above.join(' / ')}</span>}
      </>
    ),
  },
  { key: 'kind', header: 'Kind', sortValue: (m) => (m.is_site ? 'Site' : 'Folder'), render: (m) => (m.is_site ? 'Site' : count(m.sites, 'site')) },
  { key: 'devices', header: 'Devices', align: 'right', sortValue: (m) => m.devices },
  {
    key: 'state',
    header: 'State',
    sortValue: (m) => m.down,
    render: (m) => <span className={cx('whitespace-nowrap rounded px-2 py-0.5 text-[13px] font-medium', TONES[m.down > 0 ? 'crit' : 'ok'])}>{m.down > 0 ? `✕ ${m.down} down` : '✓ Up'}</span>,
  },
]

const FACETS: Facet<MapChoice>[] = [
  { key: 'kind', label: 'Kind', of: (m) => (m.is_site ? { key: 'site', name: 'Site' } : { key: 'folder', name: 'Folder' }) },
  { key: 'state', label: 'State', of: (m) => (m.down > 0 ? { key: 'down', name: 'With devices down' } : { key: 'up', name: 'Up' }) },
]
const SEARCH = (m: MapChoice) => [m.name, ...m.above]

/** Where the sites are, and every map that Sentinel draws by itself. */
export function Maps() {
  const choices = useMapChoices()
  return (
    <div className="flex flex-col gap-4 xl:h-full xl:min-h-[34rem]">
      <PageHeader title="Maps" />
      <div className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)] gap-4 xl:grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)]">
        <SitesCard />
        <div className="min-w-0 xl:min-h-0">
          {choices.isError && !choices.data ? (
            <ErrorState error={choices.error} what="the maps" onRetry={() => void choices.refetch()} />
          ) : (
            <SiftedTable
              label="Maps"
              facets={FACETS}
              search={SEARCH}
              placeholder="Site or folder"
              columns={COLUMNS}
              rows={choices.data ?? []}
              rowKey={(m) => String(m.id)}
              loading={choices.isPending}
              empty={<EmptyState title="No maps yet">A map appears by itself once a site has a switch, router or firewall.</EmptyState>}
            />
          )}
        </div>
      </div>
    </div>
  )
}

function SitesCard() {
  const me = useMe()
  const folders = useFolders()
  const board = useSurveillance()
  const places = usePlaces()
  const [editing, setEditing] = useState<Folder>()
  const sites = (folders.data ?? []).filter((f) => f.site)
  const placed = sites.flatMap((f): Place[] => {
    const { latitude, longitude } = f.site ?? {}
    if (latitude == null || longitude == null) return []
    const cells = board.data?.sites.find((s) => s.id === f.id)?.cells ?? []
    const { tone, icon, name } = cells.length > 0 ? look(worst(cells)) : { tone: 'muted' as const, icon: '·', name: 'no hosts' }
    return [{ id: f.id, name: f.name, latitude, longitude, tone, icon, state: name }]
  })
  const without = sites.filter((f) => !placed.some((p) => p.id === f.id))
  const mayEdit = canEverywhere(me, 'inventory.edit')
  const failed = [folders, places].find((q) => q.isError && !q.data)
  return (
    <Card
      title="Sites"
      className="flex flex-col"
      actions={
        <span className="flex flex-wrap items-center justify-end gap-3">
          {mayEdit && without.length > 0 && (
            <Popover label={`${without.length} without a position`} title="Sites without a position">
              {(close) => (
                <ul>
                  {without.map((f) => (
                    <li key={f.id}>
                      <button
                        type="button"
                        className="w-full truncate rounded px-2 py-1.5 text-left text-sm hover:bg-raised"
                        onClick={() => {
                          close()
                          setEditing(f)
                        }}
                      >
                        {f.name}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </Popover>
          )}
          {me.access.admin && places.data?.tiles === null && placed.length > 0 && (
            <Link to="/admin/settings" className="text-brand hover:underline">
              Add a background
            </Link>
          )}
        </span>
      }
    >
      <div className="h-[26rem] xl:h-auto xl:min-h-0 xl:flex-1">
        {failed ? (
          <ErrorState error={failed.error} what="the sites" onRetry={() => void failed.refetch()} />
        ) : !folders.data || !places.data ? (
          <Loading full />
        ) : placed.length === 0 ? (
          <EmptyState title="No site has a position yet">Give a site its latitude and longitude, and it shows here.</EmptyState>
        ) : (
          <GeoMap places={placed} links={places.data.links} tiles={places.data.tiles} now={places.data.now} />
        )}
      </div>
      {placed.length > 0 && (places.data?.links.length ?? 0) > 0 && (
        <div className="mt-3">
          <Legend color="use" drawn={false} />
        </div>
      )}
      {editing && folders.data && <FolderDialog folders={folders.data} folder={editing} site onClose={() => setEditing(undefined)} />}
    </Card>
  )
}
