import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { SEVERITIES } from '../host/triggers'
import type { Severity } from '../host/host'
import { useTimePeriods } from '../settings/time-periods'
import { Button, Checkbox, Modal, Select, TextInput } from '../ui'
import { CHANNEL_KINDS } from './channels'
import { useStepUp } from '../auth/step-up'
import { andUp, mediaPath, type Channel, type Media } from './media'

/** A new way to reach someone, or changes to one. */
export function MediaDialog({ media, channels, user, onClose }: { media?: Media; channels: Channel[]; user?: number; onClose: () => void }) {
  const client = useQueryClient()
  const periods = useTimePeriods()
  const always = periods.data?.find((p) => p.built_in === 'always')
  const [channel, setChannel] = useState(media?.channel_id ?? channels.find((c) => c.personal)?.id ?? 0)
  const [address, setAddress] = useState(media?.address ?? '')
  const [severity, setSeverity] = useState<Severity>(media?.min_severity ?? 'warning')
  const [period, setPeriod] = useState<number | null>(media?.time_period_id ?? null)
  const [enabled, setEnabled] = useState(media?.enabled ?? true)
  const path = mediaPath(user)
  const guard = useStepUp()
  const done = async () => {
    await client.invalidateQueries({ queryKey: ['media'] })
    onClose()
  }
  const save = useMutation({
    mutationFn: () => {
      const body = { channel_id: channel, address: address.trim() || null, min_severity: severity, time_period_id: period, enabled }
      return guard(() => (media ? api('PUT', `${path}/${media.id}`, body) : api('POST', path, body)))
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => guard(() => api('DELETE', `${path}/${media?.id}`)), onSuccess: done })
  const chosen = channels.find((c) => c.id === channel)
  const email = chosen?.kind === 'email'
  const error = (field: string) => fieldError(save.error, field)
  return (
    <Modal
      open
      onClose={onClose}
      title={media ? 'Edit media' : 'Add media'}
      footer={
        <>
          {media && (
            <Button className="mr-auto" busy={remove.isPending} onClick={() => remove.mutate()}>
              Remove
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="media" busy={save.isPending}>
            {media ? 'Save' : 'Add'}
          </Button>
        </>
      }
    >
      <form
        id="media"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <Select label="Media" value={String(channel)} onChange={(e) => setChannel(Number(e.target.value))} options={channels.filter((c) => c.personal).map((c) => ({ value: String(c.id), label: c.name }))} error={error('channel_id')} />
        <TextInput
          label={CHANNEL_KINDS[chosen?.kind ?? '']?.person?.label ?? 'Send to'}
          type={email ? 'email' : 'text'}
          required={!email}
          maxLength={320}
          value={address}
          onChange={(e) => setAddress(e.target.value)}
          help={email ? 'The address of the account when empty.' : undefined}
          error={error('address')}
        />
        <div className="grid gap-4 sm:grid-cols-2">
          <Select label="Severities" value={severity} onChange={(e) => setSeverity(e.target.value as Severity)} options={SEVERITIES.map((s) => ({ value: s.value, label: andUp(s.value) }))} error={error('min_severity')} />
          <Select
            label="When"
            value={String(period ?? always?.id ?? '')}
            onChange={(e) => setPeriod(Number(e.target.value))}
            options={(periods.data ?? []).map((p) => ({ value: String(p.id), label: p.name }))}
            error={error('time_period_id')}
          />
        </div>
        <Checkbox label="In use" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
        <FormError error={save.error ?? remove.error} shown={['channel_id', 'address', 'min_severity', 'time_period_id']} />
      </form>
    </Modal>
  )
}
