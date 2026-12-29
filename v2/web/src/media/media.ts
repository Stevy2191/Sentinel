// Media servers. The server part: crates/sentinel-server/src/media and
// api/media.rs.
import { parseTarget } from '../add/picks'
import type { Offer } from '../devices/devices'
import { uptime } from '../system/health'

export interface MediaApp {
  id: string
  name: string
  /** Where its key is made, and which one is enough. */
  key: { before: string; permission: string; after: string }
  example: string
}

/** Those that Sentinel can read, in the order they are offered. */
export const APPS: [MediaApp, ...MediaApp[]] = [
  {
    id: 'silo',
    name: 'Silo',
    key: { before: 'In Silo, open Admin > Sign-in & Security > API Keys and make a key that is limited to', permission: 'admin:monitor:read', after: 'It can read, and change nothing.' },
    example: 'https://media.example.org',
  },
]

/** What `/media/test` found. */
export interface MediaFound {
  ok: boolean
  message: string
  version: string | null
  read_only: boolean | null
  in_the_open: boolean
  missing: string[]
  offers: Offer[]
}

const about = (offers: Offer[], metric: string) => offers.filter((o) => o.params.metric === metric)

/** "3 libraries, up for 12 days" */
export function factsText(offers: Offer[]): string {
  const libraries = about(offers, 'media_titles').length
  const up = about(offers, 'media_uptime')[0]?.value
  return [libraries > 0 && `${libraries} ${libraries === 1 ? 'library' : 'libraries'}`, up != null && `up for ${uptime(up)}`].filter(Boolean).join(', ')
}

/** Those a person chooses from; the rest have a graph in any case. */
export const toChoose = (offers: Offer[]) => offers.filter((o) => o.recommend !== 'graph')

/** What to send for the chosen ones. The first check has the key. */
export const toMediaChecks = (offers: Offer[], token: string) => offers.map((o) => ({ kind: 'media' as const, name: o.name, params: o.params, secrets: o.params.part === 'answers' ? { token } : {} }))

/** Where the host is, and a name for it. */
export function hostOf(url: string): { address: string | null; dns_name: string | null; name: string } {
  const at = parseTarget(url)
  return { ...at, name: at.dns_name?.split('.')[0] ?? '' }
}
