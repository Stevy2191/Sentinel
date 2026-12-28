import { useDeviceValues } from '../devices/ports'
import { uptime } from '../system/health'
import { valueOf } from './server'

const DAY = 86_400

/** " · up 43 days", as its agent says. */
export function UpFor({ host }: { host: number }) {
  const up = valueOf(useDeviceValues(host).data, 'uptime')
  if (up?.value == null) return null
  const seconds = up.value + Math.max(0, Date.now() / 1000 - up.at)
  return <> · up {uptime(seconds < DAY ? seconds : seconds - (seconds % DAY))}</>
}
