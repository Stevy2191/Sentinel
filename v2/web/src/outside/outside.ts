import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Severity } from '../host/host'
import { LIVE } from '../live/live'
import type { Service } from '../service/service'
import { formatValue } from '../status/graph'
import type { ServiceState } from '../status/states'

export type Verdict = 'fine' | 'them' | 'them_unfelt' | 'us' | 'unclear' | 'unknown'

export interface OwnCheck {
  service_id: number | null
  /** Empty for the host's own check. */
  name: string
  state: string | null
  state_type: 'soft' | 'hard' | null
  output: string | null
  now_ms: number | null
  usual_ms: number | null
}

export interface Piece {
  from: number
  to: number
  state: 'OK' | 'WARNING' | 'CRITICAL' | 'UNKNOWN' | null
}

export interface OutsideService {
  host: { id: number; name: string }
  state: 'enabled' | 'disabled' | 'paused'
  affects: string
  page: string
  follow_route: boolean
  theirs: { service_id: number; state: string | null; says: string | null; since: number | null; at: number | null } | null
  ours: OwnCheck[]
  verdict: Verdict
  others_failing: number
  others: number
  since: number | null
  problems: number
  /** Those that need someone, the worst first; `opened` in epoch seconds. */
  open: Array<{ id: number; severity: Severity; opened: number; by: string | null }>
  day: Piece[]
}

export interface Known {
  name: string
  page: string
  feed: string
  checks: string[]
  note: string
}

export type Edition = 'commercial' | 'government'

export interface FoundFeed {
  url: string
  state: string
  says: string
  /** `product`: stands for all the parts in it. */
  parts: Array<{ name: string; state: string; product: boolean; edition: Edition | null }>
  /** Empty when it does not say where trouble is. */
  regions: string[]
}

export interface OutsideNotes {
  affects: string
  page: string
  follow_route: boolean
}

export interface NewOutside extends Omit<OutsideNotes, 'follow_route'> {
  name: string
  folder_id: number
  checks: string[]
  feed: ({ url: string } & Counts) | null
}

/** What counts of a status feed: `parts` has the words to look for when it only
 * has notices. An empty list means all. */
export interface Counts {
  parts: string[]
  edition: Edition | null
  regions: string[]
}

/** For a new service. */
export const NOTHING_CHOSEN: Counts = { parts: [], edition: 'commercial', regions: [] }

export const wordsOf = (text: string) => text.split(',').map((w) => w.trim()).filter(Boolean)

const texts = (v: unknown) => (Array.isArray(v) ? v.filter((x) => typeof x === 'string') : [])

/** What the check of a vendor's status counts now, with the names written as its
 * page writes them; the server does not mind small and capital letters. */
export function countsOf(params: Record<string, unknown>, found?: FoundFeed): Counts {
  const as = (names: string[]) => (n: string) => (names.includes(n) ? n : (names.find((x) => x.toLowerCase() === n.toLowerCase()) ?? n))
  return {
    parts: texts(params.parts).map(as(found?.parts.map((p) => p.name) ?? [])),
    edition: params.edition === 'commercial' || params.edition === 'government' ? params.edition : null,
    regions: texts(params.regions).map(as(found?.regions ?? [])),
  }
}

/** The settings of that check with other choices. */
export function withCounts(params: Record<string, unknown>, { parts, edition, regions }: Counts): Record<string, unknown> {
  const rest = Object.fromEntries(Object.entries(params).filter(([k]) => k !== 'edition' && k !== 'regions'))
  return { ...rest, parts, ...(edition && { edition }), ...(regions.length > 0 && { regions }) }
}

/** The parts of one edition; those of none belong to each. */
export const partsFor = (found: FoundFeed, edition: Edition | null) => found.parts.filter((p) => !edition || !p.edition || p.edition === edition)

/** Those chosen that the page does not have. A name without its group stands for
 * the parts with that name in any group (`chosen()` in `feed.rs`). */
export const notListed = (all: FoundFeed['parts'], picked: string[]) =>
  picked.filter((n) => {
    const name = n.toLowerCase()
    return !all.some((p) => p.name.toLowerCase() === name || p.name.toLowerCase().endsWith(`: ${name}`))
  })

export function useOutside(enabled = true) {
  return useQuery({ enabled, queryKey: ['outside'], queryFn: ({ signal }) => api<OutsideService[]>('GET', '/outside', undefined, signal), meta: LIVE, refetchInterval: 60_000 })
}

export function useKnown() {
  return useQuery({ queryKey: ['outside', 'known'], queryFn: ({ signal }) => api<Known[]>('GET', '/outside/known', undefined, signal), staleTime: Infinity })
}

export const useLook = () => useMutation({ mutationFn: (link: string) => api<FoundFeed>('POST', '/outside/look', { link }) })

/** The same without being asked, for a service that is there already. */
export const useFeed = (link: string) =>
  useQuery({ enabled: link !== '', queryKey: ['outside', 'look', link], queryFn: ({ signal }) => api<FoundFeed>('POST', '/outside/look', { link }, signal), staleTime: 'static', gcTime: 0, retry: false })

function useSaving<T, R = void>(send: (body: T) => Promise<R>) {
  const client = useQueryClient()
  return useMutation({ mutationFn: send, onSuccess: () => client.invalidateQueries() })
}

export const useAddOutside = () => useSaving((body: NewOutside) => api<{ id: number; name: string }>('POST', '/outside', body))
/** `check`: the one of the vendor's status, with other settings. */
export const useSaveOutside = () =>
  useSaving(async ({ host, check, ...body }: OutsideNotes & { host: number; check?: Pick<Service, 'id' | 'name' | 'params'> }) => {
    if (check) await api('PUT', `/services/${check.id}`, { name: check.name, params: check.params, secrets: {} })
    await api('PUT', `/outside/${host}`, body)
  })
export const useForgetOutside = () => useSaving((host: number) => api('DELETE', `/outside/${host}`))

export const VERDICTS: Record<Verdict, { icon: string; word: string; kind: 'ok' | 'warn' | 'crit' | 'plain'; rank: number }> = {
  us: { icon: '✕', word: 'Us', kind: 'crit', rank: 0 },
  them: { icon: '▲', word: 'Them', kind: 'warn', rank: 1 },
  unclear: { icon: '?', word: 'Not clear', kind: 'plain', rank: 2 },
  them_unfelt: { icon: '▲', word: 'Them, not felt here', kind: 'warn', rank: 3 },
  unknown: { icon: '–', word: 'Not known yet', kind: 'plain', rank: 4 },
  fine: { icon: '✓', word: 'All good', kind: 'ok', rank: 5 },
}

/** What the verdict rests on, when that is not in the row already. */
export function because(s: Pick<OutsideService, 'verdict' | 'others' | 'others_failing' | 'theirs'>): string | null {
  switch (s.verdict) {
    case 'us':
      return `${s.others_failing} of ${s.others} ${s.others === 1 ? 'other fails' : 'others fail'} from here too`
    case 'unclear':
      if (s.others === 0) return 'Nothing to compare it with'
      return s.others_failing === 0 ? 'Everything else works from here' : `Only ${s.others_failing} of ${s.others} others ${s.others_failing === 1 ? 'fails' : 'fail'} too`
    default:
      return null
  }
}

/** A check's state as the badge knows it. */
export function badgeState(state: string | null): ServiceState {
  switch (state) {
    case 'OK':
    case 'UP':
      return 'ok'
    case 'WARNING':
      return 'warning'
    case 'CRITICAL':
    case 'DOWN':
      return 'critical'
    case null:
      return 'pending'
    default:
      return 'unknown'
  }
}

const RANK: Partial<Record<ServiceState, number>> = { ok: 0, pending: 1, unknown: 2, warning: 3, critical: 4 }
const rank = (c: OwnCheck) => RANK[badgeState(c.state)] ?? 0

/** The one that matters most. */
export const worstOf = (checks: OwnCheck[]) => [...checks].sort((a, b) => rank(b) - rank(a))[0]

/** "180 ms", with what is usual when it takes much longer now. */
export function timeText(c: Pick<OwnCheck, 'now_ms' | 'usual_ms'>): string | null {
  if (c.now_ms === null) return null
  const now = formatValue(c.now_ms, 'ms')
  const slow = c.usual_ms !== null && c.now_ms > c.usual_ms * 2 && c.now_ms - c.usual_ms > 50
  return slow && c.usual_ms !== null ? `${now} (usually ${formatValue(c.usual_ms, 'ms')})` : now
}

/** A vendor's own words, without the state in front, which the badge shows. */
export const plain = (said: string | null) => (said ?? '').replace(/^(OK|WARNING|CRITICAL|UNKNOWN): /, '')

/** The worst first. */
export const byVerdict = (all: OutsideService[]) => [...all].sort((a, b) => VERDICTS[a.verdict].rank - VERDICTS[b.verdict].rank || a.host.name.localeCompare(b.host.name))
