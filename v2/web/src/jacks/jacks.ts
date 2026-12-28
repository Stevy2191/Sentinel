import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'

interface Ref {
  id: number
  name: string
}

/** What is on the wall. One of the two can be empty. */
export interface WallJack {
  room: string
  jack: string
}

/** A wall jack and the switch port it is patched to. */
export interface Jack extends WallJack {
  host: Ref
  port: Ref
}

/** A line of a list that changes something or cannot be used. */
export interface ReadJack extends WallJack {
  line: number
  switch: string
  port: string
  was: WallJack | null
  error: string | null
}

export interface ReadJacks {
  lines: ReadJack[]
  new: number
  changed: number
  same: number
  missing: number
  wrong: number
}

interface List {
  text: string
  complete: boolean
}

/** Of one host, or of all of them. */
export const useJacks = (host?: number) => useQuery({ queryKey: ['jacks', host ?? 'all'], queryFn: ({ signal }) => api<Jack[]>('GET', `/wall-jacks${host ? `?host=${host}` : ''}`, undefined, signal) })

export const useReadJacks = () => useMutation({ mutationFn: (list: List) => api<ReadJacks>('POST', '/wall-jacks/read', list) })

/** Every page that says where something is says its jack, too. */
function useRefresh() {
  const client = useQueryClient()
  return () => Promise.all(['jacks', 'find', 'addresses'].map((key) => client.invalidateQueries({ queryKey: [key] })))
}

export function useImportJacks() {
  const refresh = useRefresh()
  return useMutation({ mutationFn: (list: List) => api<{ new: number; changed: number; forgotten: number }>('POST', '/wall-jacks', list), onSuccess: refresh })
}

export function useSaveJack() {
  const refresh = useRefresh()
  return useMutation({ mutationFn: ({ port, room, jack }: WallJack & { port: number }) => api('PUT', `/wall-jacks/${port}`, { room, jack }), onSuccess: refresh })
}

/** "Room 214, jack 2B-17". */
export const jackText = ({ room, jack }: WallJack) => [room, jack && `jack ${jack}`].filter(Boolean).join(', ')

/** Those with the words in the switch, the port, the room or the jack. */
export function fitting(all: Jack[], text: string): Jack[] {
  const words = text.trim().toLowerCase().split(/\s+/).filter(Boolean)
  return all.filter((j) => {
    const said = [j.host.name, j.port.name, j.room, j.jack].join(' ').toLowerCase()
    return words.every((w) => said.includes(w))
  })
}
