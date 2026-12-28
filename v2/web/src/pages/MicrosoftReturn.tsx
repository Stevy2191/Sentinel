import { useEffect, useRef, type ReactNode } from 'react'
import { useMutation } from '@tanstack/react-query'
import { Link, useNavigate } from 'react-router'
import { api } from '../api/client'
import { AuthLayout } from '../auth/AuthLayout'
import { finishBody, takeNext, type MicrosoftResult, type MicrosoftTest } from '../auth/microsoft'
import { useSignedIn } from '../auth/use-signed-in'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'

/** Where Microsoft sends people back to: hands what it said to the server
 * and goes on from there. */
export function MicrosoftReturn() {
  const navigate = useNavigate()
  const signedIn = useSignedIn()
  const finish = useMutation({
    mutationFn: async () => {
      const body = finishBody(window.location.search)
      // The code works once; it need not stay in the history.
      window.history.replaceState(window.history.state, '', window.location.pathname)
      if (!body) throw new Error('Nothing came back from Microsoft. Start again on the sign-in page.')
      return api<MicrosoftResult>('POST', '/auth/microsoft/finish', body)
    },
    onSuccess: async (r) => {
      if (r.result === 'signed_in') await signedIn(takeNext())
      else if (r.result === 'second_step') {
        const next = takeNext()
        await navigate(next === null ? '/login' : `/login?next=${encodeURIComponent(next)}`, { replace: true, state: { next: r.next, second_steps: r.second_steps } })
      } else if (r.result === 'confirmed') window.close()
    },
  })
  const started = useRef(false)
  const { mutate } = finish
  useEffect(() => {
    if (started.current) return
    started.current = true
    mutate()
  }, [mutate])

  if (finish.error) {
    return (
      <AuthLayout title="Microsoft sign-in did not work">
        <div className="space-y-4">
          <FormError error={finish.error} />
          <p className="text-center text-sm">
            <Link to="/" replace className="text-brand hover:underline">
              Back to Sentinel
            </Link>
          </p>
        </div>
      </AuthLayout>
    )
  }
  if (finish.data?.result === 'confirmed') {
    return (
      <AuthLayout title="Confirmed">
        <p className="text-sm">You can close this window and go on where you were.</p>
      </AuthLayout>
    )
  }
  if (finish.data?.result === 'test') return <TestResult test={finish.data} />
  return (
    <AuthLayout title="Signing in" heading={null}>
      <Loading />
    </AuthLayout>
  )
}

/** What Microsoft said about the administrator who tried it. */
function TestResult({ test }: { test: MicrosoftTest }) {
  return (
    <AuthLayout title="Microsoft sign-in works" wide>
      <dl className="grid gap-x-6 gap-y-3 text-sm sm:grid-cols-[9rem_1fr]">
        <Row name="You are">
          {test.name || test.username} <span className="text-muted">({test.username})</span>
        </Row>
        <Row name="Access">
          {test.matched.length > 0 ? (
            <Good>Through {test.matched.join(', ')}</Good>
          ) : (
            <Bad>{test.too_many_groups ? 'You are in more groups than Microsoft lists. At Microsoft, choose “Groups assigned to the application” for the groups claim.' : 'None yet: none of your groups is in the list in Sentinel.'}</Bad>
          )}
        </Row>
        <Row name="Second step">
          {test.second_step ? <Good>Microsoft asked for one, so Sentinel does not</Good> : <Bad>Microsoft did not say it asked for one, so Sentinel asks for its own. Add the optional claim “amr” at Microsoft if it does ask.</Bad>}
        </Row>
        <Row name="Sensitive changes">{test.time_known ? <Good>Can be confirmed with Microsoft</Good> : <Bad>Cannot be confirmed with Microsoft: add the optional claim “auth_time” there.</Bad>}</Row>
        <Row name="Your groups">
          {test.groups.length > 0 ? (
            <ul className="max-h-60 space-y-1 overflow-y-auto font-mono text-xs">
              {test.groups.map((g) => (
                <li key={g}>{g}</li>
              ))}
            </ul>
          ) : (
            <Bad>Microsoft sent none. Add the groups claim to the ID token there.</Bad>
          )}
        </Row>
      </dl>
      <p className="mt-5 text-sm">
        <Link to="/admin/auth" replace className="text-brand hover:underline">
          Back to Authentication
        </Link>
      </p>
    </AuthLayout>
  )
}

function Row({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted">{name}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </>
  )
}

const Good = ({ children }: { children: ReactNode }) => (
  <span>
    <span className="text-ok">✓</span> {children}
  </span>
)
const Bad = ({ children }: { children: ReactNode }) => (
  <span>
    <span className="text-warn">⚠</span> {children}
  </span>
)
