import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

/** A group (or one person) in Active Directory and what it gives. */
export interface DirectoryGroup {
  id: number
  guid: string
  kind: 'group' | 'person'
  name: string
  role_ids: number[]
  scope: number[]
  /** The user group its people get alerts with. */
  user_group_id: number | null
  /** People with an account here through it. */
  people: number
  /** The last sync did not find it. */
  missing: boolean
}

export interface DirectorySync {
  /** When a sync last worked. */
  at: string | null
  /** Why the newest one did not. */
  error: string | null
  people: number
}

export interface Directory {
  on: boolean
  sync: DirectorySync
  groups: DirectoryGroup[]
}

/** What a search in the directory finds. */
export interface DirectoryEntry {
  guid: string
  kind: 'group' | 'person'
  name: string
  /** The sign-in name of a person; where a group is. */
  detail: string
  /** Why it cannot be added. */
  refused: string | null
}

export interface DirectoryTest {
  servers: Array<{ server: string; error: string | null }>
  /** Something to do better, though it works. */
  warnings: string[]
}

export interface DirectoryPerson {
  name: string
  username: string
  /** The groups here that let them in. */
  matched: string[]
  /** Why they do not get in. */
  refused: string | null
}

export const DIRECTORY = ['directory']
export const DIRECTORY_SETTINGS = ['directory.servers', 'directory.account', 'directory.password', 'directory.ca']

export const useDirectory = () => useQuery({ queryKey: DIRECTORY, queryFn: ({ signal }) => api<Directory>('GET', '/auth/directory', undefined, signal), refetchInterval: 60_000 })
