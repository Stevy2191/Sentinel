import { useRef, useState, type ReactNode } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { CHANNEL_KINDS } from '../alerts/channels'
import { useOutcome } from '../alerts/media'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { ME_KEY } from '../api/query-client'
import type { Me } from '../api/types'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { MailFields } from '../settings/MailFields'
import { useServerSettings, useSettingsForm, type ServerSetting } from '../settings/form'
import { Button, TextInput, cx } from '../ui'
import { WAYS, connect, type Made } from './alerts'

/** One way to hear about problems, with a test message. */
export function AlertsStep() {
  const [way, setWay] = useState('email')
  const settings = useServerSettings()
  const me = useQuery({ queryKey: ME_KEY, queryFn: ({ signal }) => api<Me>('GET', '/auth/me', undefined, signal) })
  const email = me.data?.user.email ?? ''
  return (
    <div className="space-y-4">
      <div role="radiogroup" aria-label="How" className="flex flex-wrap gap-2">
        {WAYS.map((w) => (
          <label key={w.kind} className={cx('cursor-pointer rounded-md border px-4 py-2 text-sm font-medium has-[:focus-visible]:outline has-[:focus-visible]:outline-2', way === w.kind ? 'border-brand bg-brand/15 text-brand' : 'border-line bg-raised')}>
            <input type="radio" name="way" className="sr-only" checked={way === w.kind} onChange={() => setWay(w.kind)} />
            {w.label}
          </label>
        ))}
      </div>
      {me.data && way === 'email' && settings.data && <ByEmail settings={settings.data} email={email} />}
      {me.data && way !== 'email' && <ByChannel key={way} kind={way} email={email} />}
      <FormError error={settings.error ?? me.error} />
    </div>
  )
}

function ByEmail({ settings, email }: { settings: ServerSetting[]; email: string }) {
  const guard = useStepUp()
  const { form, dirty, save } = useSettingsForm(settings)
  const [to, setTo] = useState(email)
  const test = useMutation({
    mutationFn: async () => {
      if (dirty) await save.mutateAsync()
      await guard(() => api('POST', '/settings/test-mail', { to }))
    },
  })
  return (
    <form
      className="space-y-4"
      onSubmit={(e) => {
        e.preventDefault()
        test.mutate()
      }}
    >
      <MailFields form={form} />
      <TextInput label="Send a test to" type="email" required value={to} onChange={(e) => setTo(e.target.value)} error={fieldError(test.error, 'to')} />
      <FormError error={test.error} shown={['to', 'smtp.host', 'smtp.port', 'smtp.security', 'smtp.username', 'smtp.password', 'smtp.from']} />
      <Try busy={test.isPending}>{test.isSuccess && <Good>The mail server took it. Look in your inbox, and in the junk folder.</Good>}</Try>
    </form>
  )
}

function ByChannel({ kind, email }: { kind: string; email: string }) {
  const guard = useStepUp()
  const def = CHANNEL_KINDS[kind]
  const made = useRef<Made>({})
  const [values, setValues] = useState<Record<string, string>>({})
  const [address, setAddress] = useState(kind === 'webex' ? email : '')
  const test = useMutation({ mutationFn: () => guard(() => connect(kind, values, address.trim(), made.current)) })
  const outcome = useOutcome(test.data ?? null).data
  const error = (field: string) => fieldError(test.error, field)
  return (
    <form
      className="space-y-4"
      onSubmit={(e) => {
        e.preventDefault()
        test.mutate()
      }}
    >
      {def?.settings.map((f) => (
        <TextInput key={f.key} label={f.label} required={f.required} placeholder={f.placeholder} help={f.hint} autoComplete="off" spellCheck={false} maxLength={2000} value={values[f.key] ?? ''} onChange={(e) => setValues((v) => ({ ...v, [f.key]: e.target.value }))} error={error(f.key)} />
      ))}
      {def?.person && <TextInput label={def.person.label} required autoComplete="off" spellCheck={false} maxLength={320} value={address} onChange={(e) => setAddress(e.target.value)} error={error('address')} />}
      <FormError error={test.error} shown={['address', ...(def?.settings.map((f) => f.key) ?? [])]} />
      <Try busy={test.isPending}>
        {test.isSuccess && outcome?.state === 'sent' && <Good>Sent. Did it arrive?</Good>}
        {test.isSuccess && outcome?.state === 'failed' && (
          <p role="alert" className="min-w-0 break-words text-crit">
            <span aria-hidden>✕</span> {outcome.answer}
          </p>
        )}
        {test.isSuccess && outcome?.state !== 'sent' && outcome?.state !== 'failed' && <p className="text-muted">Sending…{outcome?.answer && ` ${outcome.answer}`}</p>}
      </Try>
    </form>
  )
}

function Try({ busy, children }: { busy: boolean; children: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-3 text-sm">
      <Button type="submit" variant="primary" busy={busy}>
        Save and send a test
      </Button>
      <div role="status" className="min-w-0 flex-1">
        {children}
      </div>
    </div>
  )
}

function Good({ children }: { children: string }) {
  return (
    <p className="text-ok">
      <span aria-hidden>✓</span> {children}
    </p>
  )
}
