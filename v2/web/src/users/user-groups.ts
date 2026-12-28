import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export interface GroupMember {
  id: number
  name: string
  /** The account is turned off, so nothing is sent. */
  disabled: boolean
}

/** People that alerts go to together. */
export interface UserGroup {
  id: number
  name: string
  description: string
  members: GroupMember[]
}

export const useUserGroups = () => useQuery({ queryKey: ['user-groups'], queryFn: ({ signal }) => api<UserGroup[]>('GET', '/user-groups', undefined, signal) })
