import { useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { Button, Checkbox, Field, Select, TextInput, useToast } from '../ui'
import { CHANNEL_KINDS, WEBHOOK_JSON, channelDraft, channelInput, type ChannelDetail, type ChannelDraft, type SettingField } from './channels'
import type { Channel } from './media'
import { MessageTexts } from './MessageTexts'
import { TestChannel } from './TestChannel'
import { changes, saveText, useTexts, type TextDrafts } from './texts'

const INPUT = 'h-10 min-w-0 rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted/70'
/** Kinds people can add; email is there from the start. */
const NEW_KINDS = Object.entries(CHANNEL_KINDS)
  .filter(([kind]) => kind !== 'email')
  .map(([value, k]) => ({ value, label: k.label }))

interface Props {
  /** Undefined: a new one. */
  channel?: ChannelDetail
  /** The same in the list, for its test. */
  row?: Channel
  onSaved: (id: number) => void
  onGone: () => void
}

/** The settings of a channel, or a new one. */
export function ChannelEditor({ channel, row, onSaved, onGone }: Props) {
  const client = useQueryClient()
  const guard = useStepUp()
  const toast = useToast()
  const next = useRef(1000)
  const [start, setStart] = useState(() => channelDraft(channel?.kind ?? 'teams', channel))
  const [draft, setDraft] = useState(start)
  const texts = useTexts()
  const [textDrafts, setTextDrafts] = useState<TextDrafts>({})
  const [deleting, setDeleting] = useState(false)
  const set = (part: Partial<ChannelDraft>) => setDraft((d) => ({ ...d, ...part }))
  const value = (key: string) => draft.values[key] ?? ''
  const setValue = (key: string, text: string) => setDraft((d) => ({ ...d, values: { ...d.values, [key]: text } }))
  const changed = JSON.stringify(channelInput(draft)) !== JSON.stringify(channelInput(start))
  const newTexts = changes(texts.data, textDrafts)
  const dirty = changed || newTexts.length > 0
  const kind = CHANNEL_KINDS[draft.kind]

  const save = useMutation({
    mutationFn: async () => {
      let id = channel?.id
      if (changed || !channel) {
        const saved = await guard(() => (channel ? api<ChannelDetail>('PUT', `/alert-channels/${channel.id}`, channelInput(draft)) : api<ChannelDetail>('POST', '/alert-channels', channelInput(draft))))
        const now = channelDraft(saved.kind, saved)
        setStart(now)
        setDraft(now)
        client.setQueryData(['alert-channels', saved.id], saved)
        id = saved.id
      }
      for (const t of newTexts) await saveText(t)
      return id
    },
    onSuccess: async (id) => {
      toast.push({ kind: 'success', title: 'Channel saved' })
      await Promise.all([client.invalidateQueries({ queryKey: ['alert-channels'] }), client.invalidateQueries({ queryKey: ['alert-templates'] })])
      setTextDrafts({})
      if (!channel && id !== undefined) onSaved(id)
    },
  })
  const remove = useMutation({
    mutationFn: () => guard(() => api('DELETE', `/alert-channels/${channel?.id}`)),
    onSuccess: async () => {
      setStart(draft)
      setTextDrafts({})
      onGone()
      await Promise.all([client.invalidateQueries({ queryKey: ['alert-channels'], exact: true }), client.invalidateQueries({ queryKey: ['media'] })])
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const shown = ['kind', 'name', 'address', ...(kind?.settings.map((f) => f.key) ?? []), ...(draft.kind === 'webhook' ? ['headers', 'template', 'method'] : [])]
  const secret = (f: SettingField) => channel?.secrets_set.includes(f.key) && !draft.forget.includes(f.key)
  return (
    <form
      aria-label={channel ? channel.name : 'New channel'}
      className="space-y-4 rounded-xl border border-line bg-surface p-5"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <div className="flex flex-wrap items-center gap-2">
        <h2 className="min-w-0 flex-1 break-words text-lg font-semibold">{channel ? channel.name : 'New channel'}</h2>
        {channel && !channel.built_in && <Button onClick={() => setDeleting(true)}>Delete…</Button>}
        {row && <TestChannel channel={row} unsaved={dirty} />}
        <Button variant="primary" type="submit" busy={save.isPending} disabled={!dirty && channel !== undefined}>
          Save
        </Button>
      </div>
      {channel?.enabled && (channel.not_ready ?? channel.last_error) && (
        <p className="break-words rounded-lg bg-warn/15 px-4 py-2.5 text-sm text-warn">
          <span aria-hidden>▲</span> {channel.not_ready ?? `The last message failed: ${channel.last_error}`}
        </p>
      )}
      <FormError error={save.error} shown={shown} />
      <div className="grid gap-4 sm:grid-cols-2">
        {!channel && <Select label="Kind" value={draft.kind} onChange={(e) => setDraft((d) => ({ ...channelDraft(e.target.value), enabled: d.enabled }))} options={NEW_KINDS} error={error('kind')} />}
        <TextInput label="Name" required maxLength={64} value={draft.name} onChange={(e) => set({ name: e.target.value })} error={error('name')} />
        <Checkbox label="In use" className="h-10 items-center self-end" checked={draft.enabled} onChange={(e) => set({ enabled: e.target.checked })} />
      </div>
      {draft.kind === 'email' && (
        <p className="text-sm">
          Email uses the mail server in{' '}
          <Link to="/admin/settings" className="text-brand hover:underline">
            Settings
          </Link>
          .
        </p>
      )}
      {!kind && <p className="text-sm">The settings of this kind of channel can only be changed with the API.</p>}
      {kind?.settings.map((f) =>
        f.check ? (
          <Checkbox key={f.key} label={f.label} help={f.hint} checked={value(f.key) === 'true'} onChange={(e) => setValue(f.key, String(e.target.checked))} />
        ) : (
          <div key={f.key} className="relative">
            <TextInput
              label={f.label}
              // Not a password of this site: managers should not offer to fill it.
              autoComplete="off"
              spellCheck={false}
              required={f.required && !secret(f)}
              placeholder={secret(f) ? `Saved, hidden${f.key === 'url' && channel?.server ? ` (${channel.server})` : ''}` : f.placeholder}
              help={f.hint}
              maxLength={2000}
              value={value(f.key)}
              onChange={(e) => setValue(f.key, e.target.value)}
              error={error(f.key)}
            />
            {secret(f) && !f.required && (
              <button type="button" className="absolute right-0 top-0 text-sm text-brand hover:underline" aria-label={`Remove ${f.label.toLowerCase()}`} onClick={() => set({ forget: [...draft.forget, f.key] })}>
                Remove
              </button>
            )}
          </div>
        ),
      )}
      {kind?.place && <TextInput label={`${kind.place.label} for actions`} placeholder={kind.place.placeholder} help="When an action should post here itself. People enter their own." maxLength={320} value={draft.address} onChange={(e) => set({ address: e.target.value })} error={error('address')} />}
      {draft.kind === 'webhook' && (
        <>
          <Select label="Method" value={value('method') || 'POST'} onChange={(e) => setValue('method', e.target.value)} options={['POST', 'PUT'].map((m) => ({ value: m, label: m }))} error={error('method')} />
          <fieldset className="space-y-2">
            <legend className="mb-1.5 text-sm font-medium">Headers</legend>
            {draft.headers.map((h, i) => {
              const change = (part: Partial<typeof h>) => set({ headers: draft.headers.map((x) => (x.key === h.key ? { ...x, ...part } : x)) })
              return (
                <div key={h.key} className="flex gap-2">
                  <input aria-label={`Header ${i + 1}`} placeholder="Name" required maxLength={200} value={h.name} onChange={(e) => change({ name: e.target.value, saved: h.saved && e.target.value.toLowerCase() === start.headers.find((x) => x.key === h.key)?.name.toLowerCase() })} className={`${INPUT} w-2/5`} />
                  <input aria-label={`Value of header ${i + 1}`} placeholder={h.saved ? 'Saved, hidden' : 'Value'} autoComplete="off" required={!h.saved} maxLength={4000} value={h.value} onChange={(e) => change({ value: e.target.value })} className={`${INPUT} flex-1`} />
                  <button type="button" aria-label={`Remove header ${i + 1}`} title="Remove" onClick={() => set({ headers: draft.headers.filter((x) => x.key !== h.key) })} className="rounded px-2 text-muted hover:bg-raised hover:text-fg">
                    <span aria-hidden>✕</span>
                  </button>
                </div>
              )
            })}
            <Button size="sm" disabled={draft.headers.length >= 20} onClick={() => set({ headers: [...draft.headers, { key: next.current++, name: '', value: '', saved: false }] })}>
              + Header
            </Button>
            {error('headers') && (
              <p role="alert" className="text-sm text-crit">
                {error('headers')}
              </p>
            )}
          </fieldset>
          <Field label="JSON" error={error('template')}>
            {({ id, describedBy, invalid }) => (
              <textarea id={id} rows={8} spellCheck={false} aria-invalid={invalid || undefined} aria-describedby={describedBy} placeholder={WEBHOOK_JSON} value={value('template')} onChange={(e) => setValue('template', e.target.value)} className="w-full rounded-md border border-line bg-bg px-3 py-2 font-mono text-sm placeholder:text-muted/70" />
            )}
          </Field>
        </>
      )}
      {channel && texts.data && <MessageTexts texts={texts.data} channel={channel} drafts={textDrafts} onChange={setTextDrafts} />}
      <UnsavedGuard dirty={dirty} query />
      {deleting && (
        <Confirm title={`Delete ${channel?.name}?`} action="Delete channel" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={() => setDeleting(false)}>
          Everyone who chose it is no longer reached this way.
        </Confirm>
      )}
    </form>
  )
}
