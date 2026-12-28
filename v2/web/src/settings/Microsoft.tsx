import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { goToMicrosoft } from '../auth/microsoft'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { useFolders } from '../inventory/queries'
import { Button, Card, Modal, TextInput } from '../ui'
import { copyText } from '../ui/copy'
import { accessBody, accessProblem, useRoles, type AccessDraft, type Role } from '../users/access'
import { AccessFields } from '../users/AccessFields'
import { SettingCheck, SettingSecret, SettingText } from './fields'
import { shownValue, type SettingsForm } from './form'

export interface MicrosoftGroup {
  id: number
  object_id: string
  name: string
  role_ids: number[]
  scope: number[]
}

const SETUP = ['microsoft.tenant_id', 'microsoft.client_id', 'microsoft.client_secret']
const GROUPS = ['microsoft', 'groups']

/** Setting up Sign in with Microsoft. Administrators only. */
export function MicrosoftCard({ form, onGroup }: { form: SettingsForm; onGroup: (group: MicrosoftGroup | null) => void }) {
  const on = form.setting('microsoft.enabled')?.value === true
  // The test uses what is saved.
  const ready = SETUP.every((key) => {
    const s = form.setting(key)
    return s && s.set && form.value(key) === shownValue(s)
  })
  const setup = useQuery({ queryKey: ['microsoft', 'setup'], queryFn: ({ signal }) => api<{ redirect_uri: string | null; on: boolean }>('GET', '/auth/microsoft', undefined, signal) })
  const test = useMutation({ mutationFn: () => goToMicrosoft('test') })
  const [copied, setCopied] = useState(false)
  const back = setup.data?.redirect_uri
  return (
    <Card
      title="Sign in with Microsoft"
      detail={on ? '✓ On' : 'Off'}
      actions={
        <Button size="sm" disabled={!ready} title={ready ? undefined : 'Enter the three values below and save first'} busy={test.isPending} onClick={() => test.mutate()}>
          Test sign-in
        </Button>
      }
    >
      <div className="space-y-4">
        <FormError error={setup.error ?? test.error} />
        <SettingCheck form={form} of="microsoft.enabled" label="Show the button on the sign-in page" />
        <div className="text-sm">
          <p className="mb-1 font-medium">Redirect URI, to enter at Microsoft</p>
          {back === null && (
            <p className="text-muted">
              Set the web address in <Link to="/admin/settings" className="text-brand hover:underline">Settings</Link> first.
            </p>
          )}
          {back && (
            <div className="flex items-center gap-2">
              <code className="min-w-0 break-all rounded-md border border-line bg-bg px-2 py-1.5">{back}</code>
              <Button
                size="sm"
                onClick={() =>
                  void copyText(back).then((ok) => {
                    setCopied(ok)
                  })
                }
              >
                {copied ? 'Copied' : 'Copy'}
              </Button>
            </div>
          )}
        </div>
        <SettingText form={form} of="microsoft.tenant_id" label="Directory (tenant) ID" />
        <SettingText form={form} of="microsoft.client_id" label="Application (client) ID" />
        <SettingSecret form={form} of="microsoft.client_secret" label="Client secret" />
        <SettingCheck
          form={form}
          of="microsoft.always_second_step"
          label="Microsoft always asks for a second step"
          help="Turn this on only if your organization requires it for everyone. Otherwise Sentinel asks for its own whenever Microsoft did not."
        />
        <Groups onGroup={onGroup} />
      </div>
    </Card>
  )
}

function Groups({ onGroup }: { onGroup: (group: MicrosoftGroup | null) => void }) {
  const groups = useQuery({ queryKey: GROUPS, queryFn: ({ signal }) => api<MicrosoftGroup[]>('GET', '/auth/microsoft/groups', undefined, signal) })
  const roles = useRoles()
  const folders = useFolders()
  const error = groups.error ?? roles.error ?? folders.error
  const roleNames = (ids: number[]) => ids.map((id) => roles.data?.find((r) => r.id === id)?.name ?? '…').join(', ')
  const places = (ids: number[]) => (ids.length === 0 ? 'Every site' : ids.map((id) => folders.data?.find((f) => f.id === id)?.name ?? '…').join(', '))
  return (
    <section aria-labelledby="microsoft-groups" className="border-t border-line pt-4 text-sm">
      <div className="mb-2 flex items-center justify-between gap-2">
        <h3 id="microsoft-groups" className="font-medium">
          Who gets in
        </h3>
        <Button size="sm" onClick={() => onGroup(null)}>
          Add group
        </Button>
      </div>
      {error && <ErrorState error={error} what="the groups" onRetry={() => void groups.refetch()} />}
      {groups.data?.length === 0 && <p className="text-muted">Nobody yet. Add a group from Microsoft and what its members can do.</p>}
      {groups.data && groups.data.length > 0 && (
        <div className="md:max-h-80 overflow-auto">
          <table className="w-full" aria-label="Microsoft groups">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="py-1.5 pr-3 font-medium">Group</th>
                <th className="px-3 py-1.5 font-medium">Roles</th>
                <th className="px-3 py-1.5 font-medium">Sites</th>
                <th>
                  <span className="sr-only">Change</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {groups.data.map((g) => (
                <tr key={g.id} className="border-b border-line/60 last:border-0">
                  <td className="break-words py-2 pr-3 font-semibold">{g.name}</td>
                  <td className="px-3 py-2">{roleNames(g.role_ids)}</td>
                  <td className="px-3 py-2">{places(g.scope)}</td>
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
    </section>
  )
}

/** A new group, or changes to one. */
export function MicrosoftGroupDialog({ group, onClose }: { group: MicrosoftGroup | null; onClose: () => void }) {
  const roles = useRoles()
  const folders = useFolders()
  if (roles.data && folders.data) return <GroupForm group={group} roles={roles.data} onClose={onClose} />
  return (
    <Modal open onClose={onClose} title="Group from Microsoft">
      <FormError error={roles.error ?? folders.error} />
    </Modal>
  )
}

function GroupForm({ group, roles, onClose }: { group: MicrosoftGroup | null; roles: Role[]; onClose: () => void }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const folders = useFolders()
  const [name, setName] = useState(group?.name ?? '')
  const [object, setObject] = useState(group?.object_id ?? '')
  const [access, setAccess] = useState<AccessDraft>({ roles: group?.role_ids ?? [], scope: group && group.scope.length > 0 ? group.scope : null })
  const [tried, setTried] = useState(false)
  const [removing, setRemoving] = useState(false)
  const problem = accessProblem(access, roles)
  const done = async () => {
    await Promise.all([GROUPS, ['users']].map((queryKey) => client.invalidateQueries({ queryKey })))
    onClose()
  }
  const save = useMutation({
    mutationFn: () => {
      const body = { name, object_id: object, ...accessBody(access, roles, folders.data ?? []) }
      return guard(() => (group ? api('PUT', `/auth/microsoft/groups/${group.id}`, body) : api('POST', '/auth/microsoft/groups', body)))
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => guard(() => api('DELETE', `/auth/microsoft/groups/${group?.id}`)), onSuccess: done })
  if (removing) {
    return (
      <Confirm title={`Remove ${group?.name}?`} action="Remove group" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
        Its members are signed out and lose what it gave them. Those in no other group here can no longer sign in.
      </Confirm>
    )
  }
  return (
    <Modal
      open
      onClose={onClose}
      title={group ? `Edit ${group.name}` : 'Add a group from Microsoft'}
      footer={
        <>
          {group && (
            <Button className="mr-auto" onClick={() => setRemoving(true)}>
              Remove…
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="microsoft-group" busy={save.isPending}>
            {group ? 'Save' : 'Add group'}
          </Button>
        </>
      }
    >
      <form
        id="microsoft-group"
        className="space-y-5"
        onSubmit={(e) => {
          e.preventDefault()
          setTried(true)
          if (!problem) save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={128} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name')} />
        <TextInput
          label="Object ID"
          required
          spellCheck={false}
          autoComplete="off"
          className="font-mono"
          value={object}
          onChange={(e) => setObject(e.target.value)}
          error={fieldError(save.error, 'object_id')}
          help="On the group’s page at Microsoft. That of one person works too."
        />
        <AccessFields value={access} onChange={setAccess} roles={roles} problem={tried ? problem : undefined} />
        <FormError error={save.error} shown={['name', 'object_id']} />
      </form>
    </Modal>
  )
}
