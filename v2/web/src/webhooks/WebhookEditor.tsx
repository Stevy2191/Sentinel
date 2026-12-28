import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { HeaderFields } from '../alerts/HeaderFields'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { WORST_FIRST } from '../problems/problems'
import { Button, Checkbox, Select, TextInput, useToast } from '../ui'
import { EVENT_GROUPS, webhookDraft, webhookInput, type Webhook, type WebhookDraft, type WebhookKey } from './webhooks'

interface Props {
  /** Undefined: a new one. */
  webhook?: Webhook
  /** It has a new key, which can be shown only now. */
  onKey: (made: WebhookKey) => void
  onGone: () => void
}

/** The settings of a webhook, or a new one. */
export function WebhookEditor({ webhook: w, onKey, onGone }: Props) {
  const client = useQueryClient()
  const guard = useStepUp()
  const toast = useToast()
  const [start, setStart] = useState(() => webhookDraft(w))
  const [draft, setDraft] = useState(start)
  const [asking, setAsking] = useState<'delete' | 'key'>()
  const set = (part: Partial<WebhookDraft>) => setDraft((d) => ({ ...d, ...part }))
  const dirty = JSON.stringify(webhookInput(draft)) !== JSON.stringify(webhookInput(start))
  const refresh = () => client.invalidateQueries({ queryKey: ['webhooks'] })
  const settle = (saved: Webhook) => {
    const now = webhookDraft(saved)
    setStart(now)
    setDraft(now)
  }

  const save = useMutation({
    mutationFn: () =>
      guard(async () => {
        if (w) return settle(await api<Webhook>('PUT', `/webhooks/${w.id}`, webhookInput(draft)))
        const made = await api<WebhookKey>('POST', '/webhooks', webhookInput(draft))
        settle(made.webhook)
        return made
      }),
    onSuccess: async (made) => {
      if (made) onKey(made)
      toast.push({ kind: 'success', title: 'Webhook saved' })
      await refresh()
    },
    // The key is a secret: it goes when its dialog does.
    gcTime: 0,
  })
  const test = useMutation({
    mutationFn: () => api('POST', `/webhooks/${w?.id}/test`),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: 'Test on its way' })
      await Promise.all([refresh(), client.invalidateQueries({ queryKey: ['webhook-log', w?.id] })])
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Could not send a test', detail: e.message }),
  })
  const renew = useMutation({
    mutationFn: () => guard(() => api<WebhookKey>('POST', `/webhooks/${w?.id}/key`)),
    onSuccess: (made) => {
      setAsking(undefined)
      onKey(made)
    },
    gcTime: 0,
  })
  const remove = useMutation({
    mutationFn: () => guard(() => api('DELETE', `/webhooks/${w?.id}`)),
    onSuccess: async () => {
      setStart(draft)
      onGone()
      await refresh()
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const problems = draft.events.some((e) => e.startsWith('problem.'))
  return (
    <form
      aria-label={w ? w.name : 'New webhook'}
      className="space-y-4 rounded-xl border border-line bg-surface p-5"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <div className="flex flex-wrap items-center gap-2">
        <h2 className="min-w-0 flex-1 break-words text-lg font-semibold">{w ? w.name : 'New webhook'}</h2>
        {w && (
          <>
            <Button onClick={() => setAsking('delete')}>Delete…</Button>
            <Button onClick={() => setAsking('key')}>New key…</Button>
            <Button title={dirty ? 'Save your changes first' : undefined} disabled={dirty} busy={test.isPending} onClick={() => test.mutate()}>
              Send test
            </Button>
          </>
        )}
        <Button variant="primary" type="submit" busy={save.isPending} disabled={!dirty && w !== undefined}>
          Save
        </Button>
      </div>
      {w?.enabled && (w.not_ready ?? w.last_error) && (
        <p className="rounded-lg bg-warn/15 px-4 py-2.5 text-sm text-warn [overflow-wrap:anywhere]">
          <span aria-hidden>▲</span> {w.not_ready ?? `The last event failed: ${w.last_error}`}
        </p>
      )}
      <FormError error={save.error} shown={['name', 'url', 'events', 'min_severity', 'headers']} />
      <div className="grid gap-4 sm:grid-cols-2">
        <TextInput label="Name" required maxLength={64} value={draft.name} onChange={(e) => set({ name: e.target.value })} error={error('name')} />
        <Checkbox label="In use" className="h-10 items-center self-end" checked={draft.enabled} onChange={(e) => set({ enabled: e.target.checked })} />
      </div>
      <TextInput
        label="URL"
        autoComplete="off"
        spellCheck={false}
        required={!w?.server}
        placeholder={w?.server ? `Saved, hidden (${w.server})` : 'https://…'}
        maxLength={2000}
        value={draft.url}
        onChange={(e) => set({ url: e.target.value })}
        error={error('url')}
      />
      <div className="grid gap-4 sm:grid-cols-2">
        {EVENT_GROUPS.map((g) => (
          <fieldset key={g.name} className="space-y-2 first:row-span-2">
            <legend className="mb-1.5 text-sm font-medium">{g.name}</legend>
            {g.events.map(([key, label]) => (
              <Checkbox key={key} label={label} checked={draft.events.includes(key)} onChange={(e) => set({ events: e.target.checked ? [...draft.events, key] : draft.events.filter((x) => x !== key) })} />
            ))}
          </fieldset>
        ))}
        {problems && <Select label="Problems from" value={draft.min_severity} onChange={(e) => set({ min_severity: e.target.value })} options={WORST_FIRST} help="Less severe ones are left out." error={error('min_severity')} />}
      </div>
      {error('events') && (
        <p role="alert" className="text-sm text-crit">
          {error('events')}
        </p>
      )}
      <HeaderFields headers={draft.headers} saved={start.headers} onChange={(headers) => set({ headers })} error={error('headers')} />
      <UnsavedGuard dirty={dirty} query />
      {asking === 'delete' && (
        <Confirm title={`Delete ${w?.name}?`} action="Delete webhook" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={() => setAsking(undefined)}>
          Its log goes too.
        </Confirm>
      )}
      {asking === 'key' && (
        <Confirm title={`New key for ${w?.name}?`} action="Make new key" busy={renew.isPending} error={renew.error} onConfirm={() => renew.mutate()} onClose={() => setAsking(undefined)}>
          The old one stops at once: the other system refuses events until it has the new one.
        </Confirm>
      )}
    </form>
  )
}
