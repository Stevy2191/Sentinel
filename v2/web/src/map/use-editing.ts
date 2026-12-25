import { useCallback, useEffect, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { api, ApiError } from '../api/client'
import { useToast } from '../ui'
import { isDirty, NOTHING, type Pending } from './edit'
import { mapKey, viewRequest, type MapView, type NetworkMap } from './map'

interface Edit {
  /** What it began with: the server refuses to save on top of anything else. */
  revision: number
  pending: Pending
  past: Pending[]
  /** The map with what is pending; null while there is nothing. */
  shown: NetworkMap | null
}

const why = (e: unknown) => (e instanceof ApiError ? (e.fields.add ?? e.message) : e instanceof Error ? e.message : '')

/** Changing a map by hand. Every step is laid out by the server and shown;
 * nothing counts for others before it is saved. */
export function useEditing(map: NetworkMap, view: MapView) {
  const client = useQueryClient()
  const toast = useToast()
  const [edit, setEdit] = useState<Edit | null>(null)
  const [busy, setBusy] = useState<'try' | 'save' | null>(null)
  const latest = useRef(edit)
  latest.current = edit
  // One step after the other.
  const working = useRef(false)

  const send = useCallback((path: string, revision: number, p: Pending) => api<NetworkMap>('POST', `/maps/${map.id}/changes${path}`, { view: viewRequest(view), revision, ...p }), [map.id, view])

  /** Shows the map with these. False when that cannot be. */
  const attempt = useCallback(
    async (next: Pending, past: Pending[], revision: number): Promise<boolean> => {
      if (working.current) return false
      working.current = true
      setBusy('try')
      try {
        const shown = isDirty(next) ? await send('/preview', revision, next) : null
        setEdit((e) => e && { revision, pending: next, past, shown })
        return true
      } catch (e) {
        if (e instanceof ApiError && e.status === 409) {
          // The bar above the map says who it was.
          await client.invalidateQueries({ queryKey: ['maps', map.id] })
          return false
        }
        toast.push({ kind: 'error', title: 'Could not change the map', detail: why(e) })
        return false
      } finally {
        working.current = false
        setBusy(null)
      }
    },
    [client, map.id, send, toast],
  )

  const change = useCallback(
    async (to: (p: Pending) => Pending) => {
      const e = latest.current
      return e ? attempt(to(e.pending), [...e.past, e.pending], e.revision) : false
    },
    [attempt],
  )
  const undo = useCallback(async () => {
    const e = latest.current
    const before = e?.past[e.past.length - 1]
    return e && before ? attempt(before, e.past.slice(0, -1), e.revision) : false
  }, [attempt])

  const save = async (): Promise<boolean> => {
    if (!edit || working.current) return false
    working.current = true
    setBusy('save')
    try {
      const m = await send('', edit.revision, edit.pending)
      client.setQueryData(mapKey(map.id, view), m)
      // The same map with other things shown, and others with the same cable.
      void client.invalidateQueries({ queryKey: ['maps'], refetchType: 'none' })
      setEdit(null)
      return true
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        await client.invalidateQueries({ queryKey: ['maps', map.id] })
        return false
      }
      toast.push({ kind: 'error', title: 'Could not save the map', detail: why(e) })
      return false
    } finally {
      working.current = false
      setBusy(null)
    }
  }

  const editing = edit !== null
  useEffect(() => {
    if (!editing) return
    const key = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && e.target.closest('input, textarea, select')
      if (typing || e.key.toLowerCase() !== 'z' || e.shiftKey || !(e.ctrlKey || e.metaKey)) return
      e.preventDefault()
      void undo()
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [editing, undo])

  return {
    editing,
    /** The map to show. */
    map: edit?.shown ?? map,
    /** As it is saved. */
    saved: map,
    dirty: edit !== null && isDirty(edit.pending),
    canUndo: (edit?.past.length ?? 0) > 0,
    busy,
    /** Somebody else saved meanwhile. */
    overtaken: edit !== null && map.revision !== edit.revision,
    begin: () => setEdit({ revision: map.revision, pending: NOTHING, past: [], shown: null }),
    stop: () => setEdit(null),
    /** Puts what is pending on top of what others saved. */
    join: () => (edit ? attempt(edit.pending, [], map.revision) : Promise.resolve(false)),
    change,
    undo,
    save,
  }
}

export type Editing = ReturnType<typeof useEditing>
