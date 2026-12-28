import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { ME_KEY } from '../api/query-client'
import { useStepUp } from '../auth/step-up'

export interface ServerSetting {
  key: string
  /** Always null for a secret. */
  value: string | number | boolean | null
  default: string | number | boolean | null
  secret: boolean
  /** A secret has a value. */
  set: boolean
  editable: boolean
  min: number | null
  max: number | null
}

const KEY = ['settings']

export const useServerSettings = () => useQuery({ queryKey: KEY, queryFn: ({ signal }) => api<ServerSetting[]>('GET', '/settings', undefined, signal) })

/** What someone typed or picked, by setting. */
export type Edits = Record<string, string | boolean>

/** What the server is asked to change: only what differs from now. */
export function toChanges(settings: ServerSetting[], edits: Edits): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  for (const s of settings) {
    const edit = edits[s.key]
    if (edit === undefined || edit === shownValue(s)) continue
    // Text that is no number goes as it is: the server says what is wrong.
    const n = Number(edit)
    out[s.key] = s.min === null || edit === '' || Number.isNaN(n) ? (edit === '' ? null : edit) : n
  }
  return out
}

/** A value as its field holds it. */
export const shownValue = (s: ServerSetting): string | boolean => (typeof s.value === 'boolean' ? s.value : String(s.value ?? ''))

/** The settings whose period gets shorter, so data would go. */
export function shortened(settings: ServerSetting[], edits: Edits): string[] {
  return settings.filter((s) => s.key.startsWith('retention.') && edits[s.key] !== undefined && edits[s.key] !== '' && Number(edits[s.key]) < Number(s.value)).map((s) => s.key)
}

export interface SettingsForm {
  setting: (key: string) => ServerSetting | undefined
  value: (key: string) => string | boolean
  set: (key: string, value: string | boolean) => void
  error: (key: string) => string | undefined
  /** One of these has a change that is not saved. */
  changed: (keys: string[]) => boolean
}

/** The form behind a page of settings: one Save for all of it. */
export function useSettingsForm(settings: ServerSetting[]) {
  const client = useQueryClient()
  const guard = useStepUp()
  const [edits, setEdits] = useState<Edits>({})
  const changes = toChanges(settings, edits)
  const save = useMutation({
    mutationFn: () => guard(() => api<ServerSetting[]>('PUT', '/settings', { changes })),
    onSuccess: async (now) => {
      client.setQueryData(KEY, now)
      setEdits({})
      // The name, theme and jokes come with the signed-in user.
      await client.invalidateQueries({ queryKey: ME_KEY })
    },
  })
  const form: SettingsForm = {
    setting: (key) => settings.find((s) => s.key === key),
    value: (key) => {
      const s = settings.find((x) => x.key === key)
      return edits[key] ?? (s ? shownValue(s) : '')
    },
    set: (key, value) => setEdits((e) => ({ ...e, [key]: value })),
    error: (key) => fieldError(save.error, key),
    changed: (keys) => keys.some((key) => key in changes),
  }
  return { form, edits, dirty: Object.keys(changes).length > 0, save }
}
