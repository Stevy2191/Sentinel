import { useSearchParams } from 'react-router'
import { TvFrame } from '../app/TvFrame'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { Legend } from '../map/Legend'
import { downOn, nameOf, openWhich, useMapChoices, useNetworkMap, type NetworkMap } from '../map/map'
import { Still } from '../map/Still'
import { useMapView } from '../map/use-map-view'
import { Time } from '../time/Time'
import { cx } from '../ui'

/** So many names of what is down fit beside the legend. */
const NAMES = 6

/** A network map on a wall. */
export function TvMap() {
  const [params] = useSearchParams()
  const { view, folder: last } = useMapView()
  const choices = useMapChoices()
  const which = choices.data && openWhich(choices.data, Number(params.get('folder')) || null, last)
  const query = useNetworkMap(which?.id, view, true)
  const map = query.data
  return (
    <TvFrame title={which ? `Network map: ${which.name}` : 'Network map'} back={which ? `/map?folder=${which.id}` : '/map'}>
      {choices.data && !which ? (
        <EmptyState title="No network devices yet" />
      ) : map ? (
        <section aria-label="Map" className="flex min-h-[24rem] flex-1 flex-col rounded-xl border border-line bg-surface">
          <div className={cx('min-h-0 flex-1', query.isError && 'opacity-50 grayscale')}>
            <Still map={map} view={view} most={2.5} />
          </div>
          <div className="flex flex-wrap items-center justify-between gap-x-8 gap-y-2 border-t border-line px-4 py-2.5">
            {query.isError ? (
              <span className="font-medium text-warn">
                Not updated since <Time at={query.dataUpdatedAt / 1000} style="clock" />
              </span>
            ) : (
              <Down map={map} />
            )}
            <Legend color={view.color} drawn={map.links.some((l) => l.line)} />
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

/** Names can be too small on a large map. */
function Down({ map }: { map: NetworkMap }) {
  const down = downOn(map)
  if (down.length === 0) return <p className="text-ok">✓ Nothing is down</p>
  return (
    <p>
      <strong className="font-semibold text-crit">✕ {down.length} down</strong>{' '}
      {down.slice(0, NAMES).map(nameOf).join(', ')}
      {down.length > NAMES && ` and ${down.length - NAMES} more`}
    </p>
  )
}
