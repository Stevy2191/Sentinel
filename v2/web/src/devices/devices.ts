// What Sentinel reads from a device over SNMP. The server part:
// crates/sentinel-server/src/api/devices.rs and ports.rs.
import type { ServiceState } from '../status/states'
import { metricName } from '../status/graph'

interface Named<T> {
  id: T
  name: string
}

export interface DeviceFacts {
  vendor: string | null
  model: string | null
  os: string | null
  version: string | null
  serial: string | null
  name: string | null
  location: string | null
  contact: string | null
}

/** Something of a device that can be watched. */
export interface Offer {
  name: string
  params: Record<string, unknown>
  /** `graph`: its graph is kept without a check. */
  recommend: 'watch' | 'graph' | 'offer'
  now: string
  state: Extract<ServiceState, 'ok' | 'warning' | 'critical' | 'unknown'>
  value: number | null
  unit: string
}

/** What `/devices/detect` found. */
export interface Detected {
  ok: boolean
  /** It spoke SNMP, whatever it said. */
  answered: boolean
  message: string
  address: string
  credential: Named<number> | null
  tried: Array<Named<number> & { error: string }>
  suggested_name: string | null
  kind: 'network' | 'ups' | 'printer' | null
  /** The key of its Role tag. */
  role: string | null
  profile: Named<string> | null
  facts: DeviceFacts
  description: string | null
  uptime_seconds: number | null
  offers: Offer[]
}

const both = (a: string | null, b: string | null) => {
  // Some models start with their maker's name.
  if (a && b?.toLowerCase().startsWith(a.toLowerCase())) return b
  return [a, b].filter(Boolean).join(' ')
}

/** "Cisco C9300-48P", "IOS XE 17.9.4": what there is of it. */
export const modelText = (f: DeviceFacts) => both(f.vendor, f.model)
export const versionText = (f: DeviceFacts) => both(f.os, f.version)

/** Tells offers and checks apart: what they are about, whatever their name. */
export const offerKey = (params: Record<string, unknown>) => JSON.stringify([params.part, params.metric ?? '', params.instance ?? ''])

/** The same for whoever reads it, over SNMP or as an agent. Windows calls a
 * drive `C:\\ Label:System` over SNMP, and an agent `C:`. */
export function sameKey(params: Record<string, unknown>) {
  if (params.part === 'restart' || params.metric === 'uptime') return 'restart'
  const drive = /^[a-z]:/i.exec(String(params.instance ?? ''))?.[0].toUpperCase()
  return offerKey(drive ? { ...params, instance: drive } : params)
}

export const ANSWERS = offerKey({ part: 'answers' })

export const recommended = (offers: Offer[]) => new Set(offers.filter((o) => o.recommend === 'watch').map((o) => offerKey(o.params)))

export interface OfferGroup {
  title: string
  offers: Offer[]
  /** Many alike, such as the temperatures of a chassis: folded. */
  fold: boolean
}

/** More than this many alike are folded into one line. */
const MANY = 4

/** The offers as the form shows them: single ones first, then many alike. */
export function groupOffers(offers: Offer[]): OfferGroup[] {
  const basics = offers.filter((o) => o.params.part !== 'health')
  const byMetric = new Map<string, Offer[]>()
  for (const o of offers) {
    if (o.params.part !== 'health') continue
    const metric = String(o.params.metric)
    byMetric.set(metric, [...(byMetric.get(metric) ?? []), o])
  }
  const all = [...byMetric.entries()]
  const few = all.filter(([, list]) => list.length <= MANY).flatMap(([, list]) => list)
  const many = all.filter(([, list]) => list.length > MANY).map(([metric, list]) => ({ title: metricName({ metric, instance: '' }), offers: list, fold: true }))
  return [
    { title: 'Basics', offers: basics, fold: false },
    { title: 'Health', offers: few, fold: false },
    ...many,
  ].filter((g) => g.offers.length > 0)
}

/** What to send for a chosen offer. */
export const toCheck = (o: Offer) => ({ kind: 'snmp' as const, name: o.name, params: o.params, secrets: {} })
