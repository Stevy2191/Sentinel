import { useRef, useState, type ReactNode } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { Button, Checkbox, TextInput, useToast } from '../ui'
import { emptyCondition, inputOf, newStep, type Action, type ActionInput, type Condition, type Names, type Step, type Update } from './actions'
import { ConditionLine } from './ConditionLine'
import type { Channel } from './media'
import { ReplayDialog } from './ReplayDialog'
import { StepLine } from './StepLine'

const MOST = 26
const UPDATES: Array<{ value: Update; label: string }> = [
  { value: 'acknowledged', label: 'Someone acknowledges it' },
  { value: 'worse', label: 'It gets worse' },
  { value: 'comment', label: 'Someone comments' },
]

interface Props {
  /** Null: a new one. */
  action: Action | null
  start: ActionInput
  channels: Channel[]
  names: Names
  /** Trying it, as it is here, on a problem of the past. */
  replaying: boolean
  onReplayed: () => void
  onSaved: (action: Action) => void
  onGone: () => void
}

interface Draft extends Omit<ActionInput, 'conditions' | 'steps'> {
  conditions: Array<{ key: number; value: Condition }>
  steps: Array<{ key: number; value: Step }>
}

/** Rows people add and take away need keys of their own. */
const toDraft = (a: ActionInput): Draft => ({ ...inputOf(a), conditions: a.conditions.map((value, key) => ({ key, value })), steps: a.steps.map((value, key) => ({ key, value })) })
const fromDraft = (d: Draft): ActionInput => ({ ...d, conditions: d.conditions.map((c) => c.value), steps: d.steps.map((s) => s.value) })

/** Which problems an action is about, and what it does. */
export function ActionEditor({ action, start, channels, names, replaying, onReplayed, onSaved, onGone }: Props) {
  const client = useQueryClient()
  const toast = useToast()
  const next = useRef(1000)
  const [first, setFirst] = useState(() => JSON.stringify(inputOf(start)))
  const [draft, setDraft] = useState(() => toDraft(start))
  const [deleting, setDeleting] = useState(false)
  const set = (part: Partial<Draft>) => setDraft((d) => ({ ...d, ...part }))
  const body = fromDraft(draft)
  const now = JSON.stringify(body)
  // A new one that nobody touched has nothing to lose.
  const dirty = now !== first
  const formula = draft.combine !== 'all' && draft.combine !== 'any'
  const several = draft.conditions.length > 1

  const save = useMutation({
    mutationFn: () => {
      const input = { ...body, combine: several ? body.combine : 'all' }
      return action ? api<Action>('PUT', `/alert-actions/${action.id}`, input) : api<Action>('POST', '/alert-actions', input)
    },
    onSuccess: async (saved) => {
      setFirst(JSON.stringify(inputOf(saved)))
      setDraft(toDraft(saved))
      toast.push({ kind: 'success', title: 'Action saved' })
      await client.invalidateQueries({ queryKey: ['alert-actions'] })
      onSaved(saved)
    },
  })
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/alert-actions/${action?.id}`),
    onSuccess: async () => {
      setFirst(now)
      await client.invalidateQueries({ queryKey: ['alert-actions'] })
      onGone()
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  return (
    <form
      aria-label={action ? action.name : 'New action'}
      className="space-y-5"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <Box>
        <div className="flex flex-wrap items-end gap-x-5 gap-y-3">
          <div className="min-w-48 flex-1">
            <TextInput label="Name" required maxLength={64} value={draft.name} onChange={(e) => set({ name: e.target.value })} error={error('name')} />
          </div>
          <Checkbox label="Enabled" className="h-10 items-center" checked={draft.enabled} onChange={(e) => set({ enabled: e.target.checked })} />
          <div className="flex gap-2">
            {action && !action.built_in && <Button onClick={() => setDeleting(true)}>Delete…</Button>}
            <Button variant="primary" type="submit" busy={save.isPending} disabled={!dirty && action !== null}>
              Save
            </Button>
          </div>
        </div>
        <FormError error={save.error} shown={['name', 'conditions', 'combine', 'steps']} />
      </Box>

      <Box
        title="Which problems"
        action={
          <Button size="sm" disabled={draft.conditions.length >= MOST} onClick={() => set({ conditions: [...draft.conditions, { key: next.current++, value: emptyCondition('folder') }] })}>
            + Condition
          </Button>
        }
      >
        {draft.conditions.length === 0 && <p className="text-sm">Every problem.</p>}
        <ul>
          {draft.conditions.map(({ key, value }, i) => (
            <ConditionLine
              key={key}
              index={i}
              value={value}
              onChange={(v) => set({ conditions: draft.conditions.map((c) => (c.key === key ? { key, value: v } : c)) })}
              onRemove={() => set({ conditions: draft.conditions.filter((c) => c.key !== key) })}
            />
          ))}
        </ul>
        <Wrong text={error('conditions')} />
        {several && (
          <div className="flex flex-wrap items-center gap-2 pt-2 text-sm">
            <select aria-label="How the conditions go together" value={formula ? 'formula' : draft.combine} onChange={(e) => set({ combine: e.target.value === 'formula' ? body.conditions.map((_, i) => String.fromCharCode(65 + i)).join(' and ') : e.target.value })} className="h-10 rounded-md border border-line bg-bg px-3">
              <option value="all">All must be true</option>
              <option value="any">Any one is enough</option>
              <option value="formula">A formula</option>
            </select>
            {formula && <input aria-label="Formula" required maxLength={500} placeholder="A and (B or C)" value={draft.combine} onChange={(e) => set({ combine: e.target.value })} className="h-10 min-w-48 flex-1 rounded-md border border-line bg-bg px-3 font-mono" />}
          </div>
        )}
        <Wrong text={error('combine')} />
        <p className="pt-2 text-sm text-muted">Never during downtime, and never for symptoms of another problem.</p>
      </Box>

      <Box
        title="Steps"
        action={
          <Button size="sm" disabled={draft.steps.length >= MOST} onClick={() => set({ steps: [...draft.steps, { key: next.current++, value: newStep(Math.max(...body.steps.map((s) => s.after_minutes || 0)) + 30) }] })}>
            + Step
          </Button>
        }
      >
        <ol className="divide-y divide-line/60">
          {draft.steps.map(({ key, value }, i) => (
            <StepLine
              key={key}
              index={i}
              value={value}
              channels={channels}
              names={names}
              onChange={(v) => set({ steps: draft.steps.map((s) => (s.key === key ? { key, value: v } : s)) })}
              onRemove={draft.steps.length > 1 ? () => set({ steps: draft.steps.filter((s) => s.key !== key) }) : null}
            />
          ))}
        </ol>
        <Wrong text={error('steps')} />
      </Box>

      <Box title="Tell them again when">
        <div className="flex flex-wrap gap-x-6 gap-y-2">
          <Checkbox label="It is over" checked={draft.recovery} onChange={(e) => set({ recovery: e.target.checked })} />
          {UPDATES.map((u) => (
            <Checkbox key={u.value} label={u.label} checked={draft.updates.includes(u.value)} onChange={(e) => set({ updates: UPDATES.map((x) => x.value).filter((x) => (x === u.value ? e.target.checked : draft.updates.includes(x))) })} />
          ))}
        </div>
      </Box>

      {replaying && <ReplayDialog action={{ ...body, combine: several ? body.combine : 'all' }} onClose={onReplayed} />}
      <UnsavedGuard dirty={dirty} query />
      {deleting && (
        <Confirm title={`Delete ${action?.name}?`} action="Delete action" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={() => setDeleting(false)}>
          Nobody hears from it any more, also not that a problem is over.
        </Confirm>
      )}
    </form>
  )
}

function Box({ title, action, children }: { title?: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section aria-label={title} className="rounded-xl border border-line bg-surface p-5">
      {title && (
        <div className="mb-2 flex items-center gap-3">
          <h2 className="flex-1 font-semibold">{title}</h2>
          {action}
        </div>
      )}
      {children}
    </section>
  )
}

function Wrong({ text }: { text?: string }) {
  return (
    text && (
      <p role="alert" className="mt-1 text-sm text-crit">
        {text}
      </p>
    )
  )
}
