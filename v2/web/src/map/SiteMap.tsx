import { Link } from 'react-router'
import { Card } from '../ui'
import { count, downOn, useNetworkMap } from './map'
import { Still } from './Still'
import { useMapView } from './use-map-view'

/** The map of a site on its page. It fills what the column has left. */
export function SiteMap({ site }: { site: number }) {
  const { view } = useMapView()
  const { data } = useNetworkMap(site, view)
  const map = data?.id === site ? data : undefined
  const down = map ? downOn(map).length : 0
  const { width = 2, height = 1 } = map?.drawing ?? {}
  return (
    <Card
      title="Site map"
      className="flex grow flex-col md:max-xl:col-span-2"
      detail={map && <>{down > 0 ? <span className="text-crit">{down} down</span> : count(map.devices.length, 'device')}</>}
      actions={
        <Link to={`/map?folder=${site}`} className="text-brand hover:underline">
          Open full map
        </Link>
      }
    >
      <Link
        to={`/map?folder=${site}`}
        aria-hidden
        tabIndex={-1}
        className="block max-h-[32rem] w-full grow overflow-hidden rounded-md border border-line bg-bg hover:border-brand"
        // As high as the map needs, within reason.
        style={{ aspectRatio: Math.min(2.4, Math.max(1.5, width / height)) }}
      >
        {map && <Still map={map} view={view} />}
      </Link>
    </Card>
  )
}
