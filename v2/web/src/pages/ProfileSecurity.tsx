import { useState, type ReactNode } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import type { MfaStatus, Passkey, Session } from '../api/types'
import { AuthenticatorSetup } from '../auth/AuthenticatorSetup'
import { browserName } from '../auth/browser-name'
import { ChangePassword } from '../auth/ChangePassword'
import { RecoveryCodes } from '../auth/RecoveryCodes'
import { useMe } from '../auth/session'
import { useStepUp } from '../auth/step-up'
import { deviceName, passkeysSupported, registerPasskey } from '../auth/webauthn'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Time } from '../time/Time'
import { Button, Modal, TextInput, useToast } from '../ui'

const KEY = ['your-security']
type Open = { what: 'password' } | { what: 'authenticator' } | { what: 'passkey' } | { what: 'codes'; codes: string[]; first?: boolean } | { what: 'remove'; passkey: Passkey } | null

/** How you sign in, and where you are signed in. */
export function ProfileSecurity() {
  const { user } = useMe()
  const client = useQueryClient()
  const toast = useToast()
  const guard = useStepUp()
  const [open, setOpen] = useState<Open>(null)
  const close = () => setOpen(null)
  // A dialog also says it closed when the recovery codes take its place.
  const closeSetup = () => setOpen((o) => (o?.what === 'codes' ? o : null))
  const done = (title: string, detail?: string) => {
    close()
    toast.push({ kind: 'success', title, detail })
    void client.invalidateQueries({ queryKey: KEY })
  }
  /** A first second step comes with recovery codes, and is asked for from then on. */
  const added = (title: string, codes: string[] | null, detail?: string) => {
    done(title, codes ? 'Sentinel asks for it at every sign-in from now on.' : detail)
    if (codes) setOpen({ what: 'codes', codes, first: true })
  }
  const failed = (title: string) => (e: Error) => toast.push({ kind: 'error', title, detail: e.message })

  const mfa = useQuery({ queryKey: [...KEY, 'mfa'], queryFn: ({ signal }) => api<MfaStatus>('GET', '/auth/mfa', undefined, signal) })
  const passkeys = useQuery({ queryKey: [...KEY, 'passkeys'], queryFn: ({ signal }) => api<Passkey[]>('GET', '/auth/passkeys', undefined, signal) })
  const sessions = useQuery({ queryKey: [...KEY, 'sessions'], queryFn: ({ signal }) => api<Session[]>('GET', '/auth/sessions', undefined, signal) })

  const newCodes = useMutation({
    mutationFn: () => guard(() => api<{ recovery_codes: string[] }>('POST', '/auth/mfa/recovery-codes')),
    onSuccess: (r) => {
      setOpen({ what: 'codes', codes: r.recovery_codes })
      void client.invalidateQueries({ queryKey: KEY })
    },
    onError: failed('No new recovery codes'),
  })
  const signOut = useMutation({
    mutationFn: (id: number | 'others') => (id === 'others' ? api('POST', '/auth/sign-out-others') : api('DELETE', `/auth/sessions/${id}`)),
    onSuccess: () => done('Signed out there'),
    onError: failed('Could not sign out there'),
  })

  const firstCodes = open?.what === 'codes' && open.first
  const error = mfa.error ?? passkeys.error ?? sessions.error
  let body: ReactNode = <Loading />
  if (error) {
    body = <ErrorState error={error} what="your security settings" onRetry={() => void client.refetchQueries({ queryKey: KEY })} />
  } else if (mfa.data && passkeys.data && sessions.data) {
    // Recovery codes stand in for a second step: without one there is nothing to recover.
    const own = mfa.data.authenticator || mfa.data.passkeys > 0
    const others = sessions.data.filter((s) => !s.current).length
    body = (
      <div className="divide-y divide-line text-sm">
        <Item name="Password" action={user.source === 'local' && <Button size="sm" onClick={() => setOpen({ what: 'password' })}>Change</Button>}>
          {user.source === 'local' ? 'Set' : user.source === 'ad' ? 'Managed in Active Directory' : 'Managed by Microsoft'}
        </Item>
        <Item
          name="Authenticator app"
          action={
            <Button size="sm" onClick={() => setOpen({ what: 'authenticator' })}>
              {mfa.data.authenticator ? 'Replace' : 'Set up'}
            </Button>
          }
        >
          {mfa.data.authenticator ? <span className="text-ok">✓ {mfa.data.required ? 'On' : 'Set up'}</span> : 'Not set up'}
          {!mfa.data.required && <span className="block text-muted">{own ? 'Sentinel does not ask for it: an administrator turned that off for you.' : 'Your password alone signs you in. Setting up an app or a passkey turns on a second step.'}</span>}
        </Item>
        {own && <Item
          name="Recovery codes"
          action={
            <Button size="sm" busy={newCodes.isPending} onClick={() => newCodes.mutate()}>
              New codes
            </Button>
          }
        >
          <span className={mfa.data.recovery_codes_left < 3 ? 'text-warn' : undefined}>
            {mfa.data.recovery_codes_left < 3 && '⚠ '}
            {mfa.data.recovery_codes_left} left
          </span>
        </Item>}
        <Item
          name="Passkeys"
          action={
            passkeysSupported() && (
              <Button size="sm" onClick={() => setOpen({ what: 'passkey' })}>
                Add
              </Button>
            )
          }
        >
          {passkeys.data.length === 0 && (passkeysSupported() ? 'None' : 'None. They need Sentinel’s own address, over HTTPS.')}
          <ul aria-label="Your passkeys" className="space-y-2">
            {passkeys.data.map((p) => (
              <li key={p.id} className="flex flex-wrap items-baseline gap-x-2">
                <span className="font-medium">{p.name}</span>
                <span className="text-muted">{p.last_used_at ? <>used <Time at={p.last_used_at} style="relative" /></> : 'not used yet'}</span>
                <TextButton label={`Remove ${p.name}`} onClick={() => setOpen({ what: 'remove', passkey: p })}>
                  Remove
                </TextButton>
              </li>
            ))}
          </ul>
        </Item>
        <Item
          name="Signed in on"
          action={
            others > 0 && (
              <Button size="sm" disabled={signOut.isPending} onClick={() => signOut.mutate('others')}>
                Sign out others
              </Button>
            )
          }
        >
          <ul aria-label="Where you are signed in" className="md:max-h-72 space-y-2 overflow-y-auto">
            {sessions.data.map((s) => (
              <li key={s.id} className="flex flex-wrap items-baseline gap-x-2">
                <span className="font-medium" title={s.user_agent ?? undefined}>
                  {browserName(s.user_agent)}
                </span>
                <span className="text-muted">
                  {s.source_ip && `${s.source_ip} · `}
                  {s.current ? 'this browser' : <>used <Time at={s.last_seen_at} style="relative" /></>}
                </span>
                {!s.current && (
                  <TextButton label={`Sign out ${browserName(s.user_agent)}`} disabled={signOut.isPending} onClick={() => signOut.mutate(s.id)}>
                    Sign out
                  </TextButton>
                )}
              </li>
            ))}
          </ul>
        </Item>
      </div>
    )
  }

  return (
    <section aria-labelledby="security" className="rounded-xl border border-line bg-surface p-6">
      <h2 id="security" className="mb-2 text-lg font-semibold">
        Security
      </h2>
      {body}
      <Modal open={open?.what === 'password'} onClose={close} title="Change your password" description="You stay signed in here and are signed out everywhere else." size="sm">
        <ChangePassword username={user.username} onDone={() => done('Password changed')} />
      </Modal>
      <Modal
        open={open?.what === 'authenticator'}
        onClose={closeSetup}
        title={mfa.data?.authenticator ? 'Replace your authenticator app' : 'Set up an authenticator app'}
        description={mfa.data?.authenticator ? 'The one you use now keeps working until you confirm the new one.' : undefined}
        size="sm"
      >
        <AuthenticatorSetup
          start={() => guard(() => api('POST', '/auth/authenticator'))}
          confirm={async (code) => {
            const { recovery_codes } = await guard(() => api<{ recovery_codes: string[] | null }>('POST', '/auth/authenticator/confirm', { code }))
            added('Authenticator app set up', recovery_codes, 'Use it from now on. Your recovery codes did not change.')
          }}
        />
      </Modal>
      <Modal open={open?.what === 'passkey'} onClose={closeSetup} title="Add a passkey" size="sm">
        <AddPasskey onDone={(codes) => added('Passkey added', codes)} />
      </Modal>
      <Modal open={open?.what === 'codes'} onClose={close} title={firstCodes ? 'Recovery codes' : 'New recovery codes'} description={firstCodes ? undefined : 'Your old codes stopped working.'} size="sm">
        {open?.what === 'codes' && <RecoveryCodes codes={open.codes} onDone={close} action="Done" />}
      </Modal>
      {open?.what === 'remove' && <RemovePasskey passkey={open.passkey} onClose={close} onDone={() => done('Passkey removed', 'Also delete it on the device, so it is not offered there any more.')} />}
    </section>
  )
}

function Item({ name, action, children }: { name: string; action?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex flex-wrap items-start gap-x-4 gap-y-2 py-3">
      <h3 className="w-36 shrink-0 text-muted">{name}</h3>
      <div className="min-w-40 flex-1">{children}</div>
      {action}
    </div>
  )
}

function TextButton({ label, disabled, onClick, children }: { label: string; disabled?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" aria-label={label} disabled={disabled} onClick={onClick} className="text-brand hover:underline disabled:opacity-50">
      {children}
    </button>
  )
}

function AddPasskey({ onDone }: { onDone: (codes: string[] | null) => void }) {
  const guard = useStepUp()
  const [name, setName] = useState(() => deviceName())
  const add = useMutation({ mutationFn: () => guard(() => registerPasskey(name.trim())), onSuccess: onDone })
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        add.mutate()
      }}
      className="space-y-4"
    >
      <p className="text-sm">Use Windows Hello, Touch ID, your phone, a password manager or a security key. Your browser asks which.</p>
      <TextInput label="Name" help="So you recognize it in the list, such as Work laptop." maxLength={64} value={name} onChange={(e) => setName(e.target.value)} />
      <FormError error={add.error} />
      <Button type="submit" variant="primary" className="w-full" disabled={!name.trim()} busy={add.isPending}>
        Create a passkey
      </Button>
    </form>
  )
}

function RemovePasskey({ passkey, onClose, onDone }: { passkey: Passkey; onClose: () => void; onDone: () => void }) {
  const guard = useStepUp()
  const remove = useMutation({ mutationFn: () => guard(() => api('DELETE', `/auth/passkeys/${passkey.id}`)), onSuccess: onDone })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Remove ${passkey.name}?`}
      size="sm"
      footer={
        <>
          <Button onClick={onClose}>Keep it</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate()}>
            Remove
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <p className="text-sm text-muted">You can no longer sign in to Sentinel with it.</p>
        <FormError error={remove.error} />
      </div>
    </Modal>
  )
}
