import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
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
  feed: { url: string; parts: string[]; edition: Edition | null; regions: string[] } | null
}

export function useOutside(enabled = true) {
  return useQuery({ enabled, queryKey: ['outside'], queryFn: ({ signal }) => api<OutsideService[]>('GET', '/outside', undefined, signal), meta: LIVE, refetchInterval: 60_000 })
}

export function useKnown() {
  return useQuery({ queryKey: ['outside', 'known'], queryFn: ({ signal }) => api<Known[]>('GET', '/outside/known', undefined, signal), staleTime: Infinity })
}

export const useLook = () => useMutation({ mutationFn: (link: string) => api<FoundFeed>('POST', '/outside/look', { link }) })

function useSaving<T, R = void>(send: (body: T) => Promise<R>) {
  const client = useQueryClient()
  return useMutation({ mutationFn: send, onSuccess: () => client.invalidateQueries() })
}

export const useAddOutside = () => useSaving((body: NewOutside) => api<{ id: number; name: string }>('POST', '/outside', body))
export const useSaveOutside = () => useSaving(({ host, ...body }: OutsideNotes & { host: number }) => api('PUT', `/outside/${host}`, body))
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

/** Services with trouble of their vendor that is felt here, by host. */
export const likelyOutside = (all: OutsideService[] | undefined) => new Set((all ?? []).filter((s) => s.verdict === 'them').map((s) => s.host.id))

/** The worst first. */
export const byVerdict = (all: OutsideService[]) => [...all].sort((a, b) => VERDICTS[a.verdict].rank - VERDICTS[b.verdict].rank || a.host.name.localeCompare(b.host.name))
