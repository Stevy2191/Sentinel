import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { useFolders } from '../inventory/queries'
import { Time } from '../time/Time'
import { Button, Card, Modal, TextInput } from '../ui'
import { useRoles } from '../users/access'
import { useUserGroups } from '../users/user-groups'
import { DIRECTORY, DIRECTORY_SETTINGS, useDirectory, type Directory, type DirectoryGroup, type DirectoryPerson, type DirectoryTest } from './directory-data'
import { SettingCheck, SettingLines, SettingSecret, SettingText } from './fields'
import type { SettingsForm } from './form'

/** What must be filled in; the certificate is for a private authority. */
const NEEDED = DIRECTORY_SETTINGS.filter((key) => key !== 'directory.ca')

/** Setting up sign-in with Active Directory. Administrators only. */
export function DirectoryCard({ form, onGroup, onTest }: { form: SettingsForm; onGroup: (group: DirectoryGroup | null) => void; onTest: () => void }) {
  const directory = useDirectory()
  // The test and the search use what is saved.
  const ready = NEEDED.every((key) => form.setting(key)?.set) && !form.changed(DIRECTORY_SETTINGS)
  const why = ready ? undefined : 'Fill in the domain controllers and the account, and save first'
  return (
    <Card
      title="Active Directory"
      detail={form.setting('directory.enabled')?.value === true ? '✓ On' : 'Off'}
      actions={
        <Button size="sm" disabled={!ready} title={why} onClick={onTest}>
          Test
        </Button>
      }
    >
      <div className="space-y-4">
        <SettingCheck form={form} of="directory.enabled" label="Let people sign in with their Windows account" />
        <SettingText form={form} of="directory.servers" label="Domain controllers, tried in order" placeholder="dc01.example.org, dc02.example.org" />
        <div className="grid gap-4 sm:grid-cols-2">
          <SettingText form={form} of="directory.account" label="Account to look people up with" placeholder="svc-sentinel" />
          <SettingSecret form={form} of="directory.password" label="Its password" />
        </div>
        <SettingLines form={form} of="directory.ca" label="Certificate of your certificate authority" placeholder="-----BEGIN CERTIFICATE-----" />
        <WhoGetsIn directory={directory.data} error={directory.error} onRetry={() => void directory.refetch()} ready={ready} why={why} onGroup={onGroup} />
      </div>
    </Card>
  )
}

interface WhoProps {
  directory: Directory | undefined
  error: Error | null
  onRetry: () => void
  ready: boolean
  why: string | undefined
  onGroup: (group: DirectoryGroup | null) => void
}

function WhoGetsIn({ directory, error, onRetry, ready, why, onGroup }: WhoProps) {
  const roles = useRoles()
  const folders = useFolders()
  const userGroups = useUserGroups()
  const failed = error ?? roles.error ?? folders.error
  const roleNames = (ids: number[]) => ids.map((id) => roles.data?.find((r) => r.id === id)?.name ?? '…').join(', ')
  const places = (ids: number[]) => (ids.length === 0 ? 'Every site' : ids.map((id) => folders.data?.find((f) => f.id === id)?.name ?? '…').join(', '))
  const alerts = (id: number | null) => (id === null ? '–' : (userGroups.data?.find((g) => g.id === id)?.name ?? '…'))
  return (
    <section aria-labelledby="directory-groups" className="border-t border-line pt-4 text-sm">
      <div className="mb-2 flex items-center justify-between gap-2">
        <h3 id="directory-groups" className="font-medium">
          Who gets in
        </h3>
        <Button size="sm" disabled={!ready} title={why} onClick={() => onGroup(null)}>
          Add group or person
        </Button>
      </div>
      {failed && <ErrorState error={failed} what="the groups" onRetry={onRetry} />}
      {directory?.groups.length === 0 && <p className="text-muted">Nobody yet.</p>}
      {directory && directory.groups.length > 0 && (
        <div className="md:max-h-80 overflow-auto">
          <table className="w-full" aria-label="Active Directory groups">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="py-1.5 pr-3 font-medium">Group</th>
                <th className="px-3 py-1.5 font-medium">Roles</th>
                <th className="px-3 py-1.5 font-medium">Sites</th>
                <th className="px-3 py-1.5 font-medium max-sm:hidden">Alerts with</th>
                <th>
                  <span className="sr-only">Change</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {directory.groups.map((g) => (
                <tr key={g.id} className="border-b border-line/60 last:border-0">
                  <td className="break-words py-2 pr-3">
                    <span className="font-semibold">{g.name}</span>
                    <span className="block text-xs text-muted">
                      {g.missing ? <span className="text-warn">⚠ Not in Active Directory any more</span> : g.kind === 'person' ? 'One person' : g.people === 1 ? '1 person' : `${g.people} people`}
                    </span>
                  </td>
                  <td className="px-3 py-2">{roleNames(g.role_ids)}</td>
                  <td className="px-3 py-2">{places(g.scope)}</td>
                  <td className="px-3 py-2 max-sm:hidden">{alerts(g.user_group_id)}</td>
                  <td className="py-1.5 text-right">
                    <Button size="sm" aria-label={`Edit ${g.name}`} onClick={() => onGroup(g)}>
                      Edit
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {directory?.on && <Sync directory={directory} />}
    </section>
  )
}

/** How up to date Sentinel is with the directory. */
function Sync({ directory: { sync } }: { directory: Directory }) {
  const client = useQueryClient()
  const run = useMutation({
    mutationFn: () => api('POST', '/auth/directory/sync'),
    onSettled: () => Promise.all([DIRECTORY, ['users']].map((queryKey) => client.invalidateQueries({ queryKey }))),
  })
  return (
    <div className="mt-3 space-y-2">
      <FormError error={run.error} />
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="min-w-0 break-words">
          {sync.error && <span className="block text-warn">⚠ {sync.error}</span>}
          <span className="text-muted">
            {sync.at ? (
              <>
                Up to date <Time at={sync.at} style="relative" />
              </>
            ) : (
              'Not looked yet'
            )}
          </span>
        </p>
        <Button size="sm" busy={run.isPending} onClick={() => run.mutate()}>
          Sync now
        </Button>
      </div>
    </div>
  )
}

/** Whether the servers answer, and whether someone would get in. */
export function DirectoryTestDialog({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState('')
  const test = useMutation({ mutationFn: () => api<DirectoryTest>('POST', '/auth/directory/test') })
  const person = useMutation({ mutationFn: () => api<DirectoryPerson>('POST', '/auth/directory/person', { username: name }) })
  return (
    <Modal open onClose={onClose} title="Test Active Directory" footer={<Button onClick={onClose}>Close</Button>}>
      <div className="space-y-6 text-sm">
        <section aria-label="Domain controllers" className="space-y-3">
          <Button size="sm" busy={test.isPending} onClick={() => test.mutate()}>
            {test.data ? 'Test again' : 'Test the servers'}
          </Button>
          <FormError error={test.error} />
          {test.data && (
            <ul className="space-y-2">
              {test.data.servers.map((s) => (
                <li key={s.server} className="flex gap-2">
                  {s.error ? <span className="text-crit">✕</span> : <span className="text-ok">✓</span>}
                  <span className="min-w-0 break-words">
                    <span className="font-medium">{s.server}</span>
                    {s.error ? <span className="block">{s.error}</span> : ' works'}
                  </span>
                </li>
              ))}
              {test.data.warnings.map((w) => (
                <li key={w} className="flex gap-2">
                  <span className="text-warn">⚠</span>
                  <span>{w}</span>
                </li>
              ))}
            </ul>
          )}
        </section>
        <form
          className="space-y-3 border-t border-line pt-4"
          onSubmit={(e) => {
            e.preventDefault()
            person.mutate()
          }}
        >
          <div className="flex items-end gap-2">
            <div className="min-w-0 flex-1">
              <TextInput label="Would this person get in?" required autoComplete="off" spellCheck={false} placeholder="User name" value={name} onChange={(e) => setName(e.target.value)} />
            </div>
            <Button type="submit" className="h-10" busy={person.isPending}>
              Look
            </Button>
          </div>
          <FormError error={person.error} />
          {person.data && (
            <p className="flex gap-2">
              {person.data.refused ? <span className="text-crit">✕</span> : <span className="text-ok">✓</span>}
              <span>
                <span className="font-medium">{person.data.name}</span> <span className="text-muted">({person.data.username})</span>
                <span className="block">{person.data.refused ?? `Gets in through ${person.data.matched.join(', ')}`}</span>
              </span>
            </p>
          )}
        </form>
      </div>
    </Modal>
  )
}
