import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { helpPath } from '../help/data'
import { Time } from '../time/Time'
import { Button, Checkbox, Modal, Select, TextInput } from '../ui'
import { SEVERITIES, metricNames, span, splitAt, type CheckAnswer, type Metric, type TestAnswer, type Trigger, type TriggerFields } from './triggers'

interface TriggerDialogProps {
  host: number
  services: string[]
  trigger?: Trigger
  onClose: () => void
}

const NEW: TriggerFields = { service: '', name: '', expression: '', recovery: '', severity: 'average', enabled: true, manual_close: false }

/** Adds or changes a trigger: checks it while typing, and tries it on the
 * last 7 days. */
export function TriggerDialog({ host, services, trigger, onClose }: TriggerDialogProps) {
  const client = useQueryClient()
  const [t, setT] = useState<TriggerFields>(trigger ?? NEW)
  const [sure, setSure] = useState(false)
  const box = useRef<HTMLTextAreaElement>(null)
  const set = (part: Partial<TriggerFields>) => setT((old) => ({ ...old, ...part }))
  const recovery = t.recovery?.trim() || null
  const done = async () => {
    await client.invalidateQueries()
    onClose()
  }
  const save = useMutation({
    mutationFn: () => {
      const body: TriggerFields = { service: t.service, name: t.name.trim(), expression: t.expression.trim(), recovery, severity: t.severity, enabled: t.enabled, manual_close: t.manual_close }
      return trigger ? api('PUT', `/triggers/${trigger.id}`, body) : api('POST', `/hosts/${host}/triggers`, body)
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => api('DELETE', `/triggers/${trigger?.id}`), onSuccess: done })
  // The answer belongs to what was tested, not to what is typed since.
  const asked = JSON.stringify([t.service, t.expression.trim(), recovery])
  const test = useMutation({
    mutationFn: async (key: string) => ({ key, answer: await api<TestAnswer>('POST', `/hosts/${host}/triggers/test`, { service: t.service, expression: t.expression.trim(), recovery }) }),
  })
  const metrics = useQuery({ queryKey: ['host', host, 'metrics'], queryFn: ({ signal }) => api<Metric[]>('GET', `/hosts/${host}/metrics`, undefined, signal) })
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined

  const insert = (text: string) => {
    const el = box.current
    const [from, to] = el ? [el.selectionStart, el.selectionEnd] : [t.expression.length, t.expression.length]
    // Now, not a frame later: the cursor must not jump under someone typing.
    flushSync(() => set({ expression: t.expression.slice(0, from) + text + t.expression.slice(to) }))
    el?.focus()
    el?.setSelectionRange(from + text.length, from + text.length)
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={trigger ? `Change ${trigger.name}` : 'Add a trigger'}
      size="lg"
      footer={
        <>
          {trigger && (
            <Button variant={sure ? 'danger' : 'secondary'} className="mr-auto" busy={remove.isPending} onClick={() => (sure ? remove.mutate() : setSure(true))}>
              {sure ? 'Yes, delete it' : 'Delete'}
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="trigger" busy={save.isPending}>
            {trigger ? 'Save' : 'Add trigger'}
          </Button>
        </>
      }
    >
      <form
        id="trigger"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={128} value={t.name} onChange={(e) => set({ name: e.target.value })} placeholder="Slow for 15 minutes" error={fieldError(save.error, 'name') ?? taken} />
        <div className="grid gap-4 sm:grid-cols-2">
          <Select
            label="Show under"
            value={t.service}
            onChange={(e) => set({ service: e.target.value })}
            options={[{ value: '', label: 'The host itself' }, ...services.map((s) => ({ value: s, label: s }))]}
            error={fieldError(save.error, 'service')}
          />
          <Select label="Severity" value={t.severity} onChange={(e) => set({ severity: e.target.value as TriggerFields['severity'] })} options={SEVERITIES} />
        </div>
        <Expression
          label="Problem while this is true"
          host={host}
          service={t.service}
          value={t.expression}
          onChange={(expression) => set({ expression })}
          placeholder="avg(rtt_avg, 15m) > 80"
          required
          input={box}
        />
        {metrics.data && metrics.data.length > 0 && (
          <div>
            <p className="mb-1.5 text-xs text-muted">Measured on this host. Click a name to use it:</p>
            <div className="flex max-h-24 flex-wrap gap-1.5 overflow-y-auto">
              {metricNames(metrics.data).map((m) => (
                <button key={m.text} type="button" title={m.from} onClick={() => insert(m.text)} className="rounded-full bg-raised px-2.5 py-0.5 font-mono text-xs hover:text-brand">
                  {m.text}
                </button>
              ))}
            </div>
          </div>
        )}
        <Expression
          label="Problem ends when this is true"
          about="Optional. Without it, the problem ends as soon as the first is no longer true."
          host={host}
          service={t.service}
          value={t.recovery ?? ''}
          onChange={(v) => set({ recovery: v })}
          placeholder="avg(rtt_avg, 15m) < 60"
        />
        <Checkbox label="Its problem can be closed by hand" checked={t.manual_close} onChange={(e) => set({ manual_close: e.target.checked })} />
        <Checkbox label="Turned on" checked={t.enabled} onChange={(e) => set({ enabled: e.target.checked })} />
        <div className="rounded-lg border border-line px-4 py-3 text-sm">
          <div className="flex flex-wrap items-center gap-3">
            <Button size="sm" busy={test.isPending} disabled={!t.expression.trim()} onClick={() => test.mutate(asked)}>
              Test on the last 7 days
            </Button>
            <span className="text-muted">When would it have fired?</span>
          </div>
          <div aria-live="polite">
            {test.data?.key === asked && <Tested answer={test.data.answer} />}
            {test.isError && test.variables === asked && <p className="mt-3 text-crit">{test.error instanceof ApiError && Object.values(test.error.fields)[0] ? Object.values(test.error.fields)[0] : test.error.message}</p>}
          </div>
        </div>
        <p className="text-sm text-muted">
          <Link to={helpPath('trigger-expressions')} target="_blank" className="text-brand hover:underline">
            What can an expression say?
          </Link>
        </p>
        {!taken && <FormError error={save.error ?? remove.error} shown={['name', 'service']} />}
      </form>
    </Modal>
  )
}

interface ExpressionProps {
  label: string
  about?: string
  host: number
  service: string
  value: string
  onChange: (v: string) => void
  placeholder: string
  required?: boolean
  input?: React.RefObject<HTMLTextAreaElement>
}

/** A box for an expression that says what is wrong with it, and where. */
function Expression({ label, about, host, service, value, onChange, placeholder, required, input }: ExpressionProps) {
  const [asked, setAsked] = useState(value.trim())
  useEffect(() => {
    const t = setTimeout(() => setAsked(value.trim()), 400)
    return () => clearTimeout(t)
  }, [value])
  const check = useQuery({
    queryKey: ['trigger-check', host, service, asked],
    queryFn: ({ signal }) => api<CheckAnswer>('POST', `/hosts/${host}/triggers/check`, { service, expression: asked }, signal),
    enabled: asked !== '',
    placeholderData: keepPreviousData,
  })
  // Only what was said about exactly this text.
  const answer = asked && asked === value.trim() && !check.isPlaceholderData ? check.data : undefined
  const problem = answer?.error
  const [before, spot, after] = problem ? splitAt(asked, problem.at) : ['', '', '']
  const missing = answer?.metrics.filter((m) => m.service === null) ?? []
  const found = answer?.metrics.filter((m) => m.service !== null) ?? []
  return (
    <div className="space-y-1.5">
      <label className="block space-y-1.5 text-sm font-medium">
        {label}
        <textarea
          ref={input}
          rows={2}
          required={required}
          spellCheck={false}
          autoCapitalize="none"
          value={value}
          onChange={(e) => onChange(e.target.value)}
          placeholder={placeholder}
          aria-invalid={!!problem || undefined}
          className={`mt-1.5 w-full rounded-md border bg-bg px-3 py-2 font-mono text-xs font-normal placeholder:text-muted/70 ${problem ? 'border-crit' : 'border-line'}`}
        />
      </label>
      <div className="space-y-1 text-xs" aria-live="polite">
        {problem && (
          <>
            <p className="text-crit">{problem.message}</p>
            <p className="break-words font-mono text-muted">
              {before}
              <span className="bg-crit/20 text-crit underline decoration-wavy underline-offset-4">{spot}</span>
              {after}
            </p>
          </>
        )}
        {found.length > 0 && (
          <p className="text-muted">
            <span aria-hidden className="text-ok">
              ✓
            </span>{' '}
            Reads {found.map((m) => `${m.metric} (${m.service || 'host check'})`).join(', ')}
          </p>
        )}
        {missing.length > 0 && (
          <p className="text-warn">
            <span aria-hidden>▲</span> Not measured here yet: {missing.map((m) => m.metric).join(', ')}. Check the name, or wait for the first result.
          </p>
        )}
        {about && <p className="text-muted">{about}</p>}
      </div>
    </div>
  )
}

function Tested({ answer: a }: { answer: TestAnswer }) {
  return (
    <div className="mt-3 space-y-2">
      <p>
        {a.times_fired === 0 ? (
          <strong className="font-semibold">It would not have fired.</strong>
        ) : (
          <>
            <strong className="font-semibold">It would have fired {a.times_fired === 1 ? 'once' : `${a.times_fired} times`}</strong>, for {span(a.firing_seconds)} in all.
          </>
        )}{' '}
        {a.unknown_seconds > 0 && <span className="text-muted">For {span(a.unknown_seconds)} there was not enough data to tell.</span>}
      </p>
      {a.periods.length > 0 && (
        <ul className="max-h-40 space-y-1 overflow-y-auto text-xs" aria-label="When it would have fired">
          {[...a.periods].reverse().map((p) => (
            <li key={p.opened} className="break-words">
              <Time at={p.opened} /> to {p.cleared ? <Time at={p.cleared} /> : 'now'} <span className="text-muted">{p.opened_with}</span>
            </li>
          ))}
        </ul>
      )}
      {a.more && <p className="text-xs text-muted">Only the first 200 are listed.</p>}
    </div>
  )
}
