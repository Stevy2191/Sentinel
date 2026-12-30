import { useState, type ReactNode } from 'react'
import { useMutation } from '@tanstack/react-query'
import { MediaCard } from '../alerts/MediaCard'
import { PageHeader } from '../app/PageHeader'
import { PAGES } from '../app/pages'
import { can, mayOpen, roleStartPage, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { usePrefs, type Prefs } from '../prefs/prefs'
import type { ThemeChoice } from '../theme/theme'
import { useServerTimeZone } from '../time/useTimeZone'
import { timeZones } from '../time/zones'
import { Button, Checkbox, Select, useToast } from '../ui'
import { ProfileCredentials } from './ProfileCredentials'
import { ProfileSecurity } from './ProfileSecurity'
import { ProfileTokens } from './ProfileTokens'

type Choices = Pick<Prefs, 'timeZone' | 'startPage' | 'theme' | 'fun'>
const SOURCES = { local: '', ad: ' (from Active Directory)', entra: ' (from Microsoft)' }

/** Your profile: how Sentinel looks for you, and how you sign in. */
export function Profile() {
  const me = useMe()
  const { prefs, save } = usePrefs()
  const serverZone = useServerTimeZone()
  const toast = useToast()
  // Only what was touched, so a change made in the menu meanwhile shows too.
  const [edits, setEdits] = useState<Partial<Choices>>({})
  const shown: Choices = { ...prefs, ...edits }
  const changed = Object.fromEntries(Object.entries(edits).filter(([k, v]) => prefs[k as keyof Choices] !== v)) as Partial<Choices>
  const dirty = Object.keys(changed).length > 0
  const edit = (change: Partial<Choices>) => setEdits((e) => ({ ...e, ...change }))

  const store = useMutation({
    mutationFn: () => save(changed),
    onSuccess: () => {
      setEdits({})
      toast.push({ kind: 'success', title: 'Profile saved' })
    },
  })
  const pages = PAGES.filter((p) => p.group && mayOpen(me, p))
  const { user, access } = me
  const fromRole = roleStartPage(me)

  return (
    <div className="space-y-6">
      <PageHeader
        title="Your profile"
        actions={
          <Button type="submit" form="choices" variant="primary" disabled={!dirty} busy={store.isPending}>
            Save
          </Button>
        }
      />
      <FormError error={store.error} />
      <div className="grid items-start gap-6 xl:grid-cols-2">
        <section aria-labelledby="you" className="rounded-xl border border-line bg-surface p-6">
          <h2 id="you" className="mb-4 text-lg font-semibold">
            You
          </h2>
          <dl className="mb-5 grid grid-cols-[8rem_1fr] gap-x-4 gap-y-2 text-sm">
            <Row name="Name">{(user.display_name || user.username) + SOURCES[user.source]}</Row>
            <Row name="Username">{user.username}</Row>
            <Row name="Email">{user.email ?? 'None'}</Row>
            <Row name="Role">
              {access.roles.map((r) => r.name).join(', ') || 'None'}
              {access.scope.length === 0 ? ', all sites' : `, ${access.scope.length} ${access.scope.length === 1 ? 'folder or site' : 'folders and sites'}`}
            </Row>
          </dl>
          <form
            id="choices"
            onSubmit={(e) => {
              e.preventDefault()
              store.mutate()
            }}
            className="max-w-md space-y-4"
          >
            <Select
              label="Time zone"
              value={shown.timeZone ?? ''}
              onChange={(e) => edit({ timeZone: e.target.value || null })}
              options={[
                { value: '', label: serverZone ? `Use the server’s (${serverZone.replace(/_/g, ' ')})` : 'Use the server’s' },
                ...timeZones(shown.timeZone ?? undefined).map((z) => ({ value: z, label: z.replace(/_/g, ' ') })),
              ]}
            />
            <Select
              label="Start page"
              help="Opens after you sign in."
              value={shown.startPage ?? (fromRole ? '' : '/')}
              onChange={(e) => edit({ startPage: e.target.value === (fromRole ? '' : '/') ? null : e.target.value })}
              options={[
                ...(fromRole ? [{ value: '', label: `Use my role’s (${PAGES.find((p) => p.path === fromRole)?.title})` }] : []),
                ...pages.map((p) => ({ value: p.path, label: p.title })),
              ]}
            />
            <Select
              label="Theme"
              value={shown.theme}
              onChange={(e) => edit({ theme: e.target.value as ThemeChoice })}
              options={[
                { value: 'dark', label: 'Dark' },
                { value: 'light', label: 'Light' },
                { value: 'system', label: 'Follow my computer' },
              ]}
            />
            <Checkbox
              label="Jokes"
              help="Beside page titles, in empty lists and a few hidden places. Never in the facts of a problem or in reports."
              checked={shown.fun}
              onChange={(e) => edit({ fun: e.target.checked })}
            />
          </form>
        </section>
        <ProfileSecurity />
      </div>
      {(can(me, 'tools.use') || can(me, 'problems.act')) && <ProfileCredentials />}
      <MediaCard title="How you get alerted" />
      {access.tokens && <ProfileTokens />}
      <UnsavedGuard dirty={dirty} />
    </div>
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
