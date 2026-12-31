import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export interface Folder {
  id: number
  parent_id: number | null
  name: string
  /** Names from the top, without "All hosts". */
  path: string[]
  notes: string
  notes_html: string
  site: Site | null
  site_id: number | null
  /** Hosts in it and in the folders below. */
  hosts: number
}

export interface Site {
  address: string | null
  latitude: number | null
  longitude: number | null
  networks: string[]
}

/** By name, as a tree reads from top to bottom: "All hosts", "Annex", "Annex / Floor 2", "HQ". */
export function byPath(a: Pick<Folder, 'path'>, b: Pick<Folder, 'path'>): number {
  for (const [i, name] of a.path.entries()) {
    const other = b.path[i]
    if (other === undefined) return 1
    const c = name.localeCompare(other, undefined, { numeric: true, sensitivity: 'base' })
    if (c !== 0) return c
  }
  return a.path.length - b.path.length
}

/** Every folder the person can see, by name, "All hosts" first. */
export function useFolders() {
  return useQuery({ queryKey: ['folders'], queryFn: async ({ signal }) => (await api<Folder[]>('GET', '/folders', undefined, signal)).sort(byPath), staleTime: 60_000 })
}

/** "HQ / Floor 2"; the top folder by its own name. */
export const folderPath = (f: Folder) => f.path.join(' / ') || f.name

export interface TagGroup {
  id: number
  built_in: string | null
  name: string
  /** What it is for. */
  description: string
  filled_by: string
  hidden: boolean
  /** Its choices are managed elsewhere (Site: Folders and sites). */
  read_only: boolean
  choices: Array<{ id: number; name: string; built_in: string | null; is_default: boolean }>
  hosts: number
  unset: number
  /** Guesses waiting in "Needs a look". */
  to_check: number
}

/** Every tag group, hidden ones and Site too. */
export function useEveryTagGroup() {
  return useQuery({ queryKey: ['tag-groups'], queryFn: ({ signal }) => api<TagGroup[]>('GET', '/tags/groups', undefined, signal), staleTime: 60_000 })
}

/** Tag groups people can pick from. Site is not one: it follows the folder. */
export function useTagGroups() {
  return useQuery({
    queryKey: ['tag-groups'],
    queryFn: ({ signal }) => api<TagGroup[]>('GET', '/tags/groups', undefined, signal),
    staleTime: 60_000,
    select: (groups) => groups.filter((g) => !g.hidden && !g.read_only && g.choices.length > 0),
  })
}
