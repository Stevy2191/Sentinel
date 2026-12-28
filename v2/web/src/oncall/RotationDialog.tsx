import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { useTimeZone } from '../time/useTimeZone'
import { toZoned } from '../time/zoned'
import { timeZones } from '../time/zones'
import { Button, Modal, Select, TextInput } from '../ui'
import type { UserGroup } from '../users/user-groups'
import type { Rotation } from './on-call'

interface Props {
  rotation?: Rotation
  /** Groups that can take turns; for a rotation that exists, all of them. */
  groups: UserGroup[]
  onClose: () => void
}

/** Who of a group takes turns, how long and in which order. */
export function RotationDialog({ rotation, groups, onClose }: Props) {
  const client = useQueryClient()
  const guard = useStepUp()
  const zone = useTimeZone()
  const [groupId, setGroupId] = useState(rotation?.group_id ?? groups[0]?.id ?? 0)
  const group = groups.find((g) => g.id === groupId)
  const everyone = (g?: UserGroup) => g?.members.filter((m) => !m.disabled).map((m) => m.id) ?? []
  // People who left the group cannot be saved again.
  const [people, setPeople] = useState(() => (rotation ? rotation.people.filter((id) => group?.members.some((m) => m.id === id)) : everyone(group)))
  const [days, setDays] = useState(String(rotation?.every_days ?? 7))
  const [starts, setStarts] = useState(() => rotation?.starts_on ?? toZoned(new Date().toISOString(), zone).slice(0, 10))
  const [handover, setHandover] = useState(rotation?.handover ?? '08:00')
  const [own, setOwn] = useState(rotation?.time_zone ?? '')
  const [deleting, setDeleting] = useState(false)
  const done = async () => {
    await client.invalidateQueries({ queryKey: ['on-call'] })
    onClose()
  }
  const save = useMutation({
    mutationFn: () => guard(() => api('PUT', `/on-call/${groupId}`, { people, every_days: Number(days), starts_on: starts, handover, time_zone: own || null })),
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => guard(() => api('DELETE', `/on-call/${groupId}`)), onSuccess: done })
  if (deleting)
    return (
      <Confirm title={`End the rotation of ${rotation?.group}?`} action="End rotation" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
        Alerts go to the whole group again.
      </Confirm>
    )
  const error = (field: string) => fieldError(save.error, field)
  const move = (i: number) => setPeople(people.map((p, k) => (k === i - 1 ? (people[i] ?? p) : k === i ? (people[i - 1] ?? p) : p)))
  const nameOf = (id: number) => group?.members.find((m) => m.id === id)?.name ?? 'Someone who left'
  const others = group?.members.filter((m) => !m.disabled && !people.includes(m.id)) ?? []
  return (
    <Modal
      open
      onClose={onClose}
      title={rotation ? `Rotation of ${rotation.group}` : 'New rotation'}
      footer={
        <>
          {rotation && (
            <Button className="mr-auto" onClick={() => setDeleting(true)}>
              End rotation…
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="rotation" busy={save.isPending}>
            {rotation ? 'Save' : 'Add rotation'}
          </Button>
        </>
      }
    >
      <form
        id="rotation"
        className="space-y-4 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        {!rotation && (
          <Select
            label="User group"
            value={String(groupId)}
            onChange={(e) => {
              const id = Number(e.target.value)
              setGroupId(id)
              setPeople(everyone(groups.find((g) => g.id === id)))
            }}
            options={groups.map((g) => ({ value: String(g.id), label: g.name }))}
          />
        )}
        <fieldset>
          <legend className="mb-1 font-medium">Order of turns</legend>
          <ol aria-label="Order of turns" className="max-h-60 divide-y divide-line/60 overflow-y-auto rounded-md border border-line">
            {people.map((id, i) => (
              <li key={id} className="flex items-center gap-2 px-3 py-1.5">
                <span className="w-6 tabular-nums text-muted">{i + 1}.</span>
                <span className="min-w-0 flex-1 break-words">{nameOf(id)}</span>
                <Button size="sm" variant="ghost" type="button" aria-label={`Move ${nameOf(id)} up`} disabled={i === 0} onClick={() => move(i)}>
                  ↑
                </Button>
                <Button size="sm" variant="ghost" type="button" aria-label={`Leave ${nameOf(id)} out`} onClick={() => setPeople(people.filter((p) => p !== id))}>
                  ✕
                </Button>
              </li>
            ))}
            {people.length === 0 && <li className="px-3 py-2 text-muted">Nobody yet</li>}
          </ol>
          {others.length > 0 && (
            <div className="mt-2 flex flex-wrap gap-2">
              {others.map((m) => (
                <Button key={m.id} size="sm" type="button" onClick={() => setPeople([...people, m.id])}>
                  + {m.name}
                </Button>
              ))}
            </div>
          )}
          {error('people') && <p className="mt-1 text-crit">{error('people')}</p>}
        </fieldset>
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Days in a turn" type="number" required min={1} max={90} value={days} onChange={(e) => setDays(e.target.value)} error={error('every_days')} />
          <TextInput label="First turn begins" type="date" required value={starts} onChange={(e) => setStarts(e.target.value)} error={error('starts_on')} />
          <TextInput label="Turns change at" type="time" required value={handover} onChange={(e) => setHandover(e.target.value)} error={error('handover')} />
          <Select label="Time zone" value={own} onChange={(e) => setOwn(e.target.value)} options={[{ value: '', label: 'Same as All hosts' }, ...timeZones(own || undefined).map((z) => ({ value: z, label: z.replaceAll('_', ' ') }))]} error={error('time_zone')} />
        </div>
        <FormError error={save.error} shown={['people', 'every_days', 'starts_on', 'handover', 'time_zone']} />
      </form>
    </Modal>
  )
}
