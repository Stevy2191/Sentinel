import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { Time } from '../time/Time'
import { useTimeZone } from '../time/useTimeZone'
import { fromZoned, toZoned } from '../time/zoned'
import { Button, Modal, Select, TextInput } from '../ui'
import type { UserGroup } from '../users/user-groups'
import type { Rotation } from './on-call'

/** Someone takes over for a while, such as during a vacation. */
export function CoverDialog({ rotation, group, onClose }: { rotation: Rotation; group: UserGroup | undefined; onClose: () => void }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const zone = useTimeZone()
  const people = group?.members.filter((m) => !m.disabled) ?? []
  const [who, setWho] = useState(String(people[0]?.id ?? ''))
  const [starts, setStarts] = useState(() => toZoned(new Date().toISOString(), zone))
  const [ends, setEnds] = useState(() => toZoned(new Date(Date.now() + 86_400_000).toISOString(), zone))
  const refresh = () => client.invalidateQueries({ queryKey: ['on-call'] })
  const save = useMutation({
    mutationFn: () => guard(() => api('POST', `/on-call/${rotation.group_id}/covers`, { user_id: Number(who), starts_at: fromZoned(starts, zone) ?? '', ends_at: fromZoned(ends, zone) ?? '' })),
    onSuccess: async () => {
      await refresh()
      onClose()
    },
  })
  const remove = useMutation({ mutationFn: (id: number) => guard(() => api('DELETE', `/on-call/covers/${id}`)), onSuccess: refresh })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Cover for ${rotation.group}`}
      footer={
        <>
          <Button onClick={onClose}>Close</Button>
          <Button variant="primary" type="submit" form="cover" busy={save.isPending}>
            Add cover
          </Button>
        </>
      }
    >
      <form
        id="cover"
        className="space-y-4 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        {rotation.covers.length > 0 && (
          <ul aria-label="Covers" className="max-h-40 divide-y divide-line/60 overflow-y-auto rounded-md border border-line">
            {rotation.covers.map((c) => (
              <li key={c.cover_id} className="flex flex-wrap items-center gap-x-2 px-3 py-1.5">
                <span className="font-medium">{c.name ?? 'Someone who left'}</span>
                <span className="flex-1 text-muted">
                  <Time at={c.starts_at} /> – <Time at={c.ends_at} />
                </span>
                <Button size="sm" variant="ghost" type="button" aria-label={`Remove the cover by ${c.name ?? 'someone who left'}`} disabled={remove.isPending} onClick={() => c.cover_id !== null && remove.mutate(c.cover_id)}>
                  ✕
                </Button>
              </li>
            ))}
          </ul>
        )}
        <Select label="Who takes over" value={who} onChange={(e) => setWho(e.target.value)} options={people.map((m) => ({ value: String(m.id), label: m.name }))} error={fieldError(save.error, 'user_id')} />
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="From" type="datetime-local" required value={starts} onChange={(e) => setStarts(e.target.value)} help={`Time zone: ${zone}.`} error={fieldError(save.error, 'starts_at')} />
          <TextInput label="Until" type="datetime-local" required value={ends} onChange={(e) => setEnds(e.target.value)} error={fieldError(save.error, 'ends_at')} />
        </div>
        <FormError error={save.error ?? remove.error} shown={['user_id', 'starts_at', 'ends_at']} />
      </form>
    </Modal>
  )
}
