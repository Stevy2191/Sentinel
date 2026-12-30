import { useQuery } from '@tanstack/react-query'
import { api, ApiError } from '../api/client'

export type Reason = 'nightly' | 'manual' | 'update'

export interface Backup {
  name: string
  bytes: number
  /** Its last trial restore. */
  tried: { at: number; error: string | null } | null
  /** Null when the file cannot be read. */
  about: {
    made_at: number
    reason: Reason
    contents: 'full' | 'settings'
    sentinel: string
    schema: number
    fit: 'ready' | 'other_key' | 'newer'
  } | null
}

export interface Backups {
  no_place: string | null
  key_saved: boolean
  job: { what: 'backup' | 'restore' | 'update'; started_at: number; running: boolean; error: string | null } | null
  last: { reason: Reason; started_at: number; finished_at: number; bytes: number | null; error: string | null } | null
  /** Null while they are off or none was tried. */
  copies: { place: string; ok_at: number | null; files: number; bytes: number; error: string | null } | null
  backups: Backup[]
}

export type Job = NonNullable<Backups['job']>

export const BACKUPS_KEY = ['backups']

/** Asks often while something runs. */
export const useBackups = () =>
  useQuery({
    queryKey: BACKUPS_KEY,
    queryFn: ({ signal }) => api<Backups>('GET', '/backups', undefined, signal),
    refetchInterval: (q) => (q.state.data?.job?.running ? 1_500 : 60_000),
  })

export const REASON: Record<Reason, string> = { nightly: 'Nightly', manual: 'By hand', update: 'Before an update' }

export const HOLDS = { full: 'Everything', settings: 'Settings' }

/** How long something took, in words. */
export function took(seconds: number): string {
  if (seconds < 1) return 'under a second'
  if (seconds < 90) return `${seconds} s`
  return `${Math.round(seconds / 60)} min`
}

/** "Keep 14 daily, 8 weekly, 12 monthly"; the ones that are 0 are left out. */
export function keeps(daily: number, weekly: number, monthly: number): string {
  const parts = [
    [daily, 'daily'],
    [weekly, 'weekly'],
    [monthly, 'monthly'],
  ].filter(([n]) => Number(n) > 0)
  return parts.length === 0 ? 'Keep only the newest' : `Keep ${parts.map(([n, of]) => `${n} ${of}`).join(', ')}`
}

/** Less than what proxies let through (Cloudflare: 100 MB). */
export const PART = 16 * 1024 * 1024

/** Where each part of a file of this size begins. */
export function parts(size: number, part = PART): number[] {
  return Array.from({ length: Math.ceil(size / part) }, (_, i) => i * part)
}

/** Sends a file in parts to an upload that `begin` starts, and gives its id;
 * `onDone` gets how much of it is there, from 0 to 1. */
export async function sendParts(path: string, begin: unknown, file: File, onDone: (share: number) => void, signal: AbortSignal): Promise<string> {
  const { id } = await api<{ id: string }>('POST', path, begin, signal)
  for (const at of parts(file.size)) {
    await send(`/api/v2${path}/${id}?at=${at}`, file.slice(at, at + PART), signal)
    onDone(Math.min(1, (at + PART) / file.size))
  }
  return id
}

/** Puts a backup file with the others on the server. */
export async function upload(file: File, onDone: (share: number) => void, signal: AbortSignal): Promise<Backup> {
  const id = await sendParts('/backups/uploads', undefined, file, onDone, signal)
  return api<Backup>('POST', `/backups/uploads/${id}`, {}, signal)
}

async function send(url: string, body: Blob, signal: AbortSignal) {
  let res: Response
  try {
    res = await fetch(url, { method: 'PUT', body, signal, credentials: 'same-origin', headers: { 'Content-Type': 'application/octet-stream' } })
  } catch (e) {
    if (signal.aborted) throw e
    throw new ApiError(0, 'unreachable', 'The connection broke off. Try again.')
  }
  if (res.ok) return
  const said = (await res.json().catch(() => null)) as { error?: { code?: string; message?: string } } | null
  throw new ApiError(res.status, said?.error?.code ?? 'unexpected', said?.error?.message ?? `The server answered with an error (${res.status}).`)
}
