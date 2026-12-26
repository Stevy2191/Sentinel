import { useMemo, useRef } from 'react'
import { useSearchParams } from 'react-router'
import { TvFrame } from '../app/TvFrame'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { Legend } from '../map/Legend'
import { downOn, nameOf, openWhich, useMapChoices, useNetworkMap, type MapView } from '../map/map'
import { SitesPicture } from '../map/SitesPicture'
import { looksOf, showsOf, siteIsDown, useSitesMap, type SitesMap } from '../map/sites'
import { Still } from '../map/Still'
import { useMapView } from '../map/use-map-view'
import { useFitted } from '../map/use-zoom'
import { Time } from '../time/Time'
import { cx } from '../ui'

/** So many names of what is down fit beside the legend. */
const NAMES = 6

/** A network map on a wall. */
export function TvMap() {
  const [params] = useSearchParams()
  const { view, folder: last, shows: kept } = useMapView()
  const choices = useMapChoices()
  const which = choices.data && openWhich(choices.data, Number(params.get('folder')) || null, last)
  // A list is nothing for a wall.
  const shows = showsOf(which?.sites ?? 0, params.get('view'), kept === 'links' ? 'sites' : kept)
  const query = useNetworkMap(shows === 'devices' ? which?.id : undefined, view, true)
  const sites = useSitesMap(shows === 'devices' ? undefined : which?.id)
  const map = query.data
  if (which && shows !== 'devices') {
    return (
      <TvFrame title={`Network map: ${which.name}`} back={`/map?folder=${which.id}&view=sites`}>
        {sites.data ? <Sites map={sites.data} color={view.color} traffic={view.traffic} old={sites.isError ? sites.dataUpdatedAt : null} /> : sites.isError ? <ErrorState error={sites.error} what="the map of the sites" onRetry={() => void sites.refetch()} /> : <Loading full />}
      </TvFrame>
    )
  }
  return (
    <TvFrame title={which ? `Network map: ${which.name}` : 'Network map'} back={which ? `/map?folder=${which.id}` : '/map'}>
      {choices.data && !which ? (
        <EmptyState title="No network devices yet" />
      ) : map ? (
        <section aria-label="Map" className="flex min-h-[24rem] flex-1 flex-col rounded-xl border border-line bg-surface">
          <div className={cx('min-h-0 flex-1', query.isError && 'opacity-50 grayscale')}>
            <Still map={map} view={view} moving={view.traffic && !query.isError} most={2.5} />
          </div>
          <div className="flex flex-wrap items-center justify-between gap-x-8 gap-y-2 border-t border-line px-4 py-2.5">
            {query.isError ? (
              <span className="font-medium text-warn">
                Not updated since <Time at={query.dataUpdatedAt / 1000} style="clock" />
              </span>
            ) : (
              <Down down={downOn(map)} />
            )}
            <Legend color={view.color} drawn={map.links.some((l) => l.line)} standby={map.links.some((l) => l.redundancy)} hypervisors={map.devices.some((x) => x.kind === 'hypervisor')} traffic={view.traffic} />
          </div>
        </section>
      ) : choices.isError || query.isError ? (
        <ErrorState error={choices.error ?? query.error} what="the network map" onRetry={() => void (choices.isError ? choices : query).refetch()} />
      ) : (
        <Loading full />
      )}
    </TvFrame>
  )
}

function Sites({ map, color, traffic, old }: { map: SitesMap; color: MapView['color']; traffic: boolean; old: number | null }) {
  const box = useRef<HTMLDivElement>(null)
  const camera = useFitted(box, map.drawing.width, map.drawing.height, 2.5)
  const looks = useMemo(() => looksOf(map, color), [map, color])
  return (
    <section aria-label="Map" className="flex min-h-[24rem] flex-1 flex-col rounded-xl border border-line bg-surface">
      <div className={cx('min-h-0 flex-1', old !== null && 'opacity-50 grayscale')}>
        <SitesPicture map={map} looks={looks} camera={camera} box={box} traffic={traffic && old === null} />
      </div>
      <div className="flex flex-wrap items-center justify-between gap-x-8 gap-y-2 border-t border-line px-4 py-2.5">
        {old !== null ? (
          <span className="font-medium text-warn">
            Not updated since <Time at={old / 1000} style="clock" />
          </span>
        ) : (
          <Down down={map.sites.filter(siteIsDown)} />
        )}
        <Legend color={color} shared={map.drawing.trunks.length > 0} traffic={traffic} />
      </div>
    </section>
  )
}

/** Names can be too small on a large map. */
function Down({ down }: { down: Array<{ name: string; label: string | null }> }) {
  if (down.length === 0) return <p className="text-ok">✓ Nothing is down</p>
  return (
    <p>
      <strong className="font-semibold text-crit">✕ {down.length} down</strong>{' '}
      {down.slice(0, NAMES).map(nameOf).join(', ')}
      {down.length > NAMES && ` and ${down.length - NAMES} more`}
    </p>
  )
}
