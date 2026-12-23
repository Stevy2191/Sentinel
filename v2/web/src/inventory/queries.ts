import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export interface Folder {
  id: number
  parent_id: number | null
  name: string
  path: string[]
  site: object | null
  site_id: number | null
}

/** Every folder the person can see, "All hosts" first. */
export function useFolders() {
  return useQuery({ queryKey: ['folders'], queryFn: ({ signal }) => api<Folder[]>('GET', '/folders', undefined, signal), staleTime: 60_000 })
}

/** "HQ / Floor 2"; the top folder by its own name. */
export const folderPath = (f: Folder) => f.path.slice(1).join(' / ') || (f.path[0] ?? f.name)

export interface TagGroup {
  id: number
  built_in: string | null
  name: string
  hidden: boolean
  read_only: boolean
  choices: Array<{ id: number; name: string; is_default: boolean }>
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
