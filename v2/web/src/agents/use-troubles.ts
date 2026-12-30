import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import type { ServiceStatus } from '../status/types'
import { diskTrouble, networkTrouble, systemTrouble, type Server } from './server'

/** What the tabs of a server's page carry. Nothing while the agent is
 * silent: what it said then is old, and the open problem says so. */
export function useTroubles(host: number, server: Server | null | undefined, services: ServiceStatus[] | undefined) {
  const on = !!server && !server.silent
  const offers = useOffers(host, on).data?.offers
  const values = useDeviceValues(host, on).data
  if (!on || !offers || !values || !services) return undefined
  return { disks: diskTrouble(offers, services), network: networkTrouble(offers, services), system: systemTrouble(values, offers, services) }
}
