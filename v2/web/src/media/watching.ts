import { useQuery } from '@tanstack/react-query'
import { ApiError, api } from '../api/client'

/** Somebody who watches or listens. Private: only for `media.view`. */
export interface Stream {
  who: string
  title: string
  show: string | null
  season: number | null
  episode: number | null
  player: string
  method: Method | null
  /** The size of the picture in the file, and as it is sent. */
  picture: string | null
  picture_sent: string | null
  bandwidth: number | null
  position: number | null
  length: number | null
  paused: boolean
}

export type Method = 'direct' | 'repacked' | 'sound' | 'converted'

export interface Watched {
  who: string
  title: string
  show: string | null
  season: number | null
  episode: number | null
  player: string
  method: Method | null
  started: number | null
  played: number | null
  length: number | null
}

/** Somebody whose permission is for other hosts. */
export const notAllowed = (e: unknown): boolean => e instanceof ApiError && e.status === 403

const retry = (count: number, e: unknown) => count < 2 && !(e instanceof ApiError && e.status < 500)

/** Each time, Sentinel asks the media server. So not with every live event. */
export const useWatching = (host: number, enabled: boolean) =>
  useQuery({ enabled, retry, queryKey: ['media', host, 'watching'], queryFn: ({ signal }) => api<{ streams: Stream[] | null; message: string | null }>('GET', `/hosts/${host}/media/watching`, undefined, signal), refetchInterval: 20_000 })

export const useWatched = (host: number, limit: number, enabled = true) =>
  useQuery({ enabled, retry, queryKey: ['media', host, 'watched', limit], queryFn: ({ signal }) => api<{ items: Watched[] | null; message: string | null }>('GET', `/hosts/${host}/media/watched?limit=${limit}`, undefined, signal), refetchInterval: 120_000 })

/** `Sample Show, S2 E4: The One`, or `Example Movie`. */
export function titleOf(s: Pick<Stream, 'title' | 'show' | 'season' | 'episode'>): string {
  const number = s.season !== null && s.episode !== null ? `S${s.season} E${s.episode}` : ''
  const of = [s.show, number].filter(Boolean).join(', ')
  return [of, s.title === s.show ? '' : s.title].filter(Boolean).join(': ') || 'Unknown'
}

export const HOW: Record<Method, string> = { direct: 'As it is', repacked: 'Repacked', sound: 'Sound converted', converted: 'Converted' }

/** `4K to 1080p`, when the picture gets another size. */
export const sizes = (s: Pick<Stream, 'method' | 'picture' | 'picture_sent'>) =>
  s.method === 'converted' && s.picture && s.picture_sent && s.picture !== s.picture_sent ? `${s.picture} to ${s.picture_sent}` : ''
