import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Folder } from '../inventory/queries'

export interface Permission {
  key: string
  name: string
  description: string
  /** Can be limited to host groups. */
  on_hosts: boolean
}

export interface Grant {
  permissions: string[]
  everywhere: boolean
  host_groups: number[]
}

export interface Role {
  id: number
  name: string
  description: string
  built_in: boolean
  admin: boolean
  grants: Grant[]
  permissions: string[]
  users: number
  /** The page to open after signing in; null is the Overview. */
  start_page: string | null
}

export interface HostGroup {
  id: number
  name: string
}

export interface Person {
  id: number
  username: string
  display_name: string
  email: string | null
  source: 'local' | 'ad' | 'entra'
  disabled: boolean
  locked: boolean
  roles: Array<{ id: number; name: string }>
  scope: Array<{ id: number; path: string }>
  /** Has an authenticator app or a passkey. */
  mfa: boolean
  /** Needs one after the password (local accounts). */
  second_step_required: boolean
  last_sign_in_at: string | null
  /** Why Active Directory keeps them out. */
  directory_out: 'disabled' | 'expired' | 'gone' | 'no_group' | null
}

export interface Invitation {
  id: number
  username: string
  display_name: string
  email: string
  roles: Array<{ id: number; name: string }>
  scope: Array<{ id: number; path: string }>
  invited_by: string | null
  expires_at: string
}

/** What someone may do and where, as the dialogs hold it. */
export interface AccessDraft {
  roles: number[]
  /** Folder ids; null: every site. */
  scope: number[] | null
}

export const usePeople = () => useQuery({ queryKey: ['users'], queryFn: ({ signal }) => api<Person[]>('GET', '/users', undefined, signal) })
export const useInvitations = () => useQuery({ queryKey: ['invitations'], queryFn: ({ signal }) => api<Invitation[]>('GET', '/users/invitations', undefined, signal) })
export const useRoles = () => useQuery({ queryKey: ['roles'], queryFn: ({ signal }) => api<Role[]>('GET', '/roles', undefined, signal) })
export const usePermissions = () => useQuery({ queryKey: ['permissions'], queryFn: ({ signal }) => api<Permission[]>('GET', '/permissions', undefined, signal), staleTime: Infinity })
export const useHostGroups = () => useQuery({ queryKey: ['host-groups'], queryFn: ({ signal }) => api<HostGroup[]>('GET', '/host-groups', undefined, signal) })

/** The access the server is asked for. Administrators are never limited. */
export function accessBody(draft: AccessDraft, roles: Role[], folders: Folder[]) {
  const admin = roles.some((r) => r.admin && draft.roles.includes(r.id))
  const picked = draft.scope ?? []
  const inside = foldersInside(folders, picked)
  return { role_ids: draft.roles, scope: admin ? [] : picked.filter((id) => !inside.has(id)) }
}

/** Why a draft cannot be saved yet. "Only some sites" with none picked would
 * otherwise mean every site. */
export function accessProblem(draft: AccessDraft, roles: Role[]): string | undefined {
  if (draft.roles.length === 0) return 'Pick at least one role.'
  const admin = roles.some((r) => r.admin && draft.roles.includes(r.id))
  if (!admin && draft.scope?.length === 0) return 'Pick at least one site or folder.'
  return undefined
}

/** Folders below a picked one: they come with it. */
export function foldersInside(folders: Folder[], picked: number[]): Set<number> {
  const parents = new Map(folders.map((f) => [f.id, f.parent_id]))
  const inside = new Set<number>()
  for (const f of folders) {
    for (let up = parents.get(f.id) ?? null; up !== null; up = parents.get(up) ?? null) {
      if (picked.includes(up)) {
        inside.add(f.id)
        break
      }
    }
  }
  return inside
}

/** One line for each of a role's grants. */
export function grantLines(role: Role, permissions: Permission[], groups: HostGroup[]): string[] {
  if (role.admin) return ['Everything, everywhere']
  const lines = role.grants
    .filter((g) => g.permissions.length > 0)
    .map((g) => {
      const what = permissions.filter((p) => g.permissions.includes(p.key)).map((p) => p.name)
      const where = g.everywhere ? 'everywhere' : `on ${g.host_groups.map((id) => groups.find((x) => x.id === id)?.name ?? 'a host group').join(', ')}`
      return `${what.join(', ')} ${where}`
    })
  return lines.length > 0 ? lines : ['See everything in their sites, change nothing']
}

export function personMatches(p: Person, query: string, role: number | null): boolean {
  if (role !== null && !p.roles.some((r) => r.id === role)) return false
  const q = query.trim().toLowerCase()
  return [p.username, p.display_name, p.email ?? ''].some((t) => t.toLowerCase().includes(q))
}

/** Whether two sets of ids are the same. */
export const sameIds = (a: number[], b: number[]) => a.length === b.length && a.every((id) => b.includes(id))
