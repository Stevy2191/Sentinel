import { useState, type FormEvent, type ReactNode } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Navigate, useNavigate } from 'react-router'
import { ApiError, api, isSignedOut } from '../api/client'
import { fieldError } from '../api/field-error'
import { ME_KEY } from '../api/query-client'
import type { Me, SetupStatus } from '../api/types'
import { Logo } from '../app/Logo'
import { usePageTitle } from '../app/page-title'
import { NewPassword } from '../auth/NewPassword'
import { longEnough } from '../auth/password'
import { RecoveryCodes } from '../auth/RecoveryCodes'
import { SecondStepSetup } from '../auth/SecondStepSetup'
import { StepUpProvider } from '../auth/StepUpProvider'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { AlertsStep } from '../setup/AlertsStep'
import { RestoreStep } from '../setup/RestoreStep'
import { timeZones } from '../time/zones'
import { Button, Select, TextInput, cx } from '../ui'

const STEPS = ['Your account', 'Server basics', 'First devices', 'Alerts']

type Stage = { at: 'account' } | { at: 'second' } | { at: 'codes'; codes: string[] } | { at: 'basics' } | { at: 'devices' } | { at: 'alerts' }
const STEP_OF: Record<Stage['at'], number> = { account: 0, second: 0, codes: 0, basics: 1, devices: 2, alerts: 3 }

/** First-run setup: the admin account, then three steps that can be skipped. */
export function Setup() {
  usePageTitle('Set up Sentinel')
  const client = useQueryClient()
  const navigate = useNavigate()
  // Where this visit is; until it moves, the server says where to start.
  const [stage, setStage] = useState<Stage | null>(null)
  const [restoring, setRestoring] = useState(false)
  const status = useQuery({
    queryKey: ['setup'],
    queryFn: ({ signal }) => api<SetupStatus>('GET', '/setup', undefined, signal),
    enabled: stage === null,
  })
  const resuming = stage === null && status.data?.step === 'continue'
  const me = useQuery({
    queryKey: ME_KEY,
    queryFn: ({ signal }) => api<Me>('GET', '/auth/me', undefined, signal),
    enabled: resuming,
  })

  const finish = useMutation({
    mutationFn: async () => {
      try {
        await api('POST', '/setup/finish')
      } catch (e) {
        // Finished in another tab, or by someone else: just as good.
        if (!(e instanceof ApiError && e.status === 409)) throw e
      }
    },
    onSuccess: async () => {
      await Promise.all([client.resetQueries({ queryKey: ['setup'] }), client.resetQueries({ queryKey: ME_KEY })])
      await navigate('/', { replace: true })
    },
  })

  if (stage === null) {
    const failed = status.error ?? (isSignedOut(me.error) ? null : me.error)
    if (failed) return <ErrorState error={failed} what="setup" onRetry={() => void (status.error ? status : me).refetch()} full />
    if (status.data?.step === 'done') return <Navigate to="/" replace />
    if (resuming && isSignedOut(me.error)) return <Navigate to="/login?next=%2Fsetup" replace />
    if (!status.data || (resuming && !me.data)) return <Loading full />
  }
  const current: Stage = stage ?? (resuming ? { at: 'basics' } : { at: 'account' })
  const step = STEP_OF[current.at]
  const skipAll = current.at === 'basics' || current.at === 'devices'

  return (
    <div className="h-full overflow-y-auto">
      <main className="mx-auto flex max-w-3xl flex-col gap-6 px-4 py-10">
        <div className="flex flex-col items-center gap-5">
          <Logo large />
          <h1 className="text-2xl font-bold">Welcome to Sentinel</h1>
          {!restoring && (
            <ol aria-label="Setup steps" className="flex flex-wrap justify-center gap-2 text-sm">
              {STEPS.map((name, i) => (
                <li
                  key={name}
                  aria-current={i === step ? 'step' : undefined}
                  className={cx('rounded-full px-3 py-1 font-medium', i === step ? 'bg-nav-active text-brand' : 'bg-raised text-muted')}
                >
                  {i < step ? '✓' : i + 1} {name}
                </li>
              ))}
            </ol>
          )}
        </div>
        <section className="rounded-xl border border-line bg-surface p-6">
          {current.at === 'account' && (restoring ? <RestoreStep onBack={() => setRestoring(false)} /> : <Account onDone={() => setStage({ at: 'second' })} />)}
          {current.at === 'second' && (
            <Narrow title="Second step at sign-in">
              <SecondStepSetup onDone={(codes) => setStage({ at: 'codes', codes })} />
            </Narrow>
          )}
          {current.at === 'codes' && (
            <Narrow>
              <RecoveryCodes codes={current.codes} onDone={() => setStage({ at: 'basics' })} />
            </Narrow>
          )}
          {current.at === 'basics' && <Basics onNext={() => setStage({ at: 'devices' })} />}
          {current.at === 'devices' && <Devices onNext={() => setStage({ at: 'alerts' })} />}
          {current.at === 'alerts' && (
            <StepUpProvider>
              <div className="space-y-5">
                <StepHeading title="How do you want to hear about problems?">Set up one way now, and others later in Configure &gt; Integrations.</StepHeading>
                <AlertsStep />
                <FormError error={finish.error} />
                <div className="flex justify-end">
                  <Button busy={finish.isPending} onClick={() => finish.mutate()}>
                    Finish
                  </Button>
                </div>
              </div>
            </StepUpProvider>
          )}
        </section>
        {current.at === 'account' && !restoring && (
          <>
            <p className="text-center text-sm">
              <button type="button" onClick={() => setRestoring(true)} className="text-brand hover:underline">
                Have a backup of another Sentinel? Restore it instead
              </button>
            </p>
            <ComingUp />
          </>
        )}
        {skipAll && (
          <div className="space-y-3 text-center text-sm text-muted">
            <FormError error={finish.error} />
            <button type="button" disabled={finish.isPending} onClick={() => finish.mutate()} className="text-brand hover:underline">
              Skip the rest and open Sentinel
            </button>
          </div>
        )}
      </main>
    </div>
  )
}

function Narrow({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <div className="mx-auto max-w-md">
      {title && <h2 className="mb-3 text-lg font-semibold">{title}</h2>}
      {children}
    </div>
  )
}

function StepHeading({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div>
      <h2 className="text-lg font-semibold">{title}</h2>
      <p className="mt-1 text-sm text-muted">{children}</p>
    </div>
  )
}

function ComingUp() {
  return (
    <section className="rounded-xl border border-line bg-surface p-6 text-sm text-muted">
      <h2 className="mb-2 text-base font-semibold text-fg">Coming up</h2>
      <p>
        <strong>2 Server basics:</strong> name, the address people use to reach it, time zone. <strong>3 First devices:</strong> add one to start with.{' '}
        <strong>4 Alerts:</strong> how you hear about problems, with a test message. Every step after this one can be skipped.
      </p>
    </section>
  )
}

function Account({ onDone }: { onDone: () => void }) {
  const [form, setForm] = useState({ code: '', display_name: '', username: '', email: '', password: '' })
  const set = (field: keyof typeof form) => (value: string) => setForm((f) => ({ ...f, [field]: value }))
  const create = useMutation({
    mutationFn: () =>
      api('POST', '/setup/account', {
        ...form,
        code: form.code.trim(),
        username: form.username.trim(),
        display_name: form.display_name.trim(),
        email: form.email.trim() || null,
      }),
    onSuccess: onDone,
  })
  const wrong = (field: string) => fieldError(create.error, field)
  const submit = (e: FormEvent) => {
    e.preventDefault()
    create.mutate()
  }
  return (
    <form onSubmit={submit} className="space-y-5">
      <StepHeading title="Create your admin account">
        A local account on this Sentinel. It’s all you need: Active Directory is optional and can be connected later in Configure &gt; Integrations.
      </StepHeading>
      <TextInput
        label="Setup code"
        required
        autoFocus
        autoComplete="off"
        spellCheck={false}
        placeholder="K7QM-3XPA"
        className="font-mono uppercase placeholder:normal-case sm:w-56"
        value={form.code}
        onChange={(e) => set('code')(e.target.value)}
        error={wrong('code')}
        help="It’s in the server’s log (look for setup_code), or run: sentinel-server setup-code"
      />
      <div className="grid gap-5 sm:grid-cols-2">
        <TextInput label="Your name" autoComplete="name" value={form.display_name} onChange={(e) => set('display_name')(e.target.value)} error={wrong('display_name')} />
        <TextInput
          label="Username"
          required
          autoComplete="username"
          autoCapitalize="none"
          spellCheck={false}
          value={form.username}
          onChange={(e) => set('username')(e.target.value)}
          error={wrong('username')}
        />
        <NewPassword required value={form.password} onChange={set('password')} error={wrong('password')} />
        <TextInput
          label="Email"
          type="email"
          autoComplete="email"
          value={form.email}
          onChange={(e) => set('email')(e.target.value)}
          error={wrong('email')}
          help="For alerts and password reset."
        />
      </div>
      <FormError error={create.error} shown={['code', 'display_name', 'username', 'password', 'email']} />
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-sm text-muted">Next: a second step for signing in, and 10 recovery codes to print or save.</p>
        <Button type="submit" variant="primary" busy={create.isPending} disabled={!longEnough(form.password)}>
          Next
        </Button>
      </div>
    </form>
  )
}

/** Skip and Next at the bottom of an optional step. */
function StepButtons({ busy, onSkip }: { busy: boolean; onSkip: () => void }) {
  return (
    <div className="flex justify-end gap-2">
      <Button onClick={onSkip} disabled={busy}>
        Skip
      </Button>
      <Button type="submit" variant="primary" busy={busy}>
        Next
      </Button>
    </div>
  )
}

function Basics({ onNext }: { onNext: () => void }) {
  const [name, setName] = useState('Sentinel')
  const [address, setAddress] = useState(window.location.origin)
  const [zone, setZone] = useState(() => Intl.DateTimeFormat().resolvedOptions().timeZone)
  const save = useMutation({
    mutationFn: () => api('POST', '/setup/basics', { server_name: name.trim(), external_url: address.trim(), time_zone: zone }),
    onSuccess: onNext,
  })
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
      className="space-y-5"
    >
      <StepHeading title="Server basics">You can change these later in Configure &gt; Settings.</StepHeading>
      <TextInput label="Name" value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'server_name')} help="Shown in the title bar and in messages." />
      <TextInput
        label="Address"
        value={address}
        onChange={(e) => setAddress(e.target.value)}
        error={fieldError(save.error, 'external_url')}
        help="What people type to open Sentinel, such as https://monitor.example.org. Links in emails use it, and passkeys only work at this address."
      />
      <Select
        label="Time zone"
        value={zone}
        onChange={(e) => setZone(e.target.value)}
        options={timeZones(zone).map((z) => ({ value: z, label: z.replace(/_/g, ' ') }))}
        error={fieldError(save.error, 'time_zone')}
        help="Folders and sites can have their own."
      />
      <FormError error={save.error} shown={['server_name', 'external_url', 'time_zone']} />
      <StepButtons busy={save.isPending} onSkip={onNext} />
    </form>
  )
}

function Devices({ onNext }: { onNext: () => void }) {
  const [name, setName] = useState('')
  const [address, setAddress] = useState('')
  const [added, setAdded] = useState<string[]>([])
  const add = useMutation({
    mutationFn: async () => {
      const where = address.trim()
      const isIp = /^[\d.]+$/.test(where) || where.includes(':')
      const host = await api<{ id: number }>('POST', '/hosts', { name: name.trim(), ...(isIp ? { address: where } : { dns_name: where }) })
      await api('POST', `/hosts/${host.id}/services`, { name: 'Ping', kind: 'icmp', params: {} })
    },
    onSuccess: () => {
      setAdded((list) => [...list, name.trim()])
      setName('')
      setAddress('')
    },
  })
  const whereError = fieldError(add.error, 'address') ?? fieldError(add.error, 'dns_name')
  return (
    <div className="space-y-5">
      <StepHeading title="Add your first devices">
        A switch, a server, your router: anything with an address. Sentinel starts by pinging it; add more checks on its page later.
      </StepHeading>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          add.mutate()
        }}
        className="space-y-4"
      >
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Name" required value={name} onChange={(e) => setName(e.target.value)} placeholder="core-sw-01" error={fieldError(add.error, 'name')} />
          <TextInput label="IP address or DNS name" required value={address} onChange={(e) => setAddress(e.target.value)} placeholder="10.20.0.2" autoCapitalize="none" spellCheck={false} error={whereError} />
        </div>
        <FormError error={add.error} shown={['name', 'address', 'dns_name']} />
        <Button type="submit" busy={add.isPending}>
          Add device
        </Button>
      </form>
      {added.length > 0 && (
        <ul aria-label="Added devices" className="divide-y divide-line rounded-lg border border-line text-sm">
          {added.map((n, i) => (
            <li key={i} className="px-3 py-2">
              <span className="text-ok">✓</span> {n}
            </li>
          ))}
        </ul>
      )}
      <div className="flex justify-end">
        <Button variant={added.length > 0 ? 'primary' : 'secondary'} onClick={onNext}>
          {added.length > 0 ? 'Next' : 'Skip'}
        </Button>
      </div>
    </div>
  )
}
