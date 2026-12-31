import { useState } from 'react'
import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { Button, Tabs } from '../ui'
import { useHostGroups, usePeople, usePermissions, useRoles, type Person, type Role } from '../users/access'
import { AddPerson } from '../users/AddPerson'
import { DeletePerson, EditPerson, PasswordDialog, SecondStepDialog } from '../users/EditPerson'
import { PeopleTab } from '../users/PeopleTab'
import { DeleteRole, RoleDialog } from '../users/RoleDialogs'
import { RolesTab } from '../users/RolesTab'
import { useUserGroups, type UserGroup } from '../users/user-groups'
import { UserGroupDialog, UserGroupsTab } from '../users/UserGroupsTab'

const TABS = ['people', 'roles', 'groups'] as const

type Dialog = { kind: 'add' | 'new-role' | 'new-group' } | { kind: 'edit-group'; group: UserGroup } | { kind: 'edit' | 'password' | 'second-step' | 'delete'; person: Person } | { kind: 'edit-role' | 'delete-role'; role: Role }

/** Who can sign in, what they may do and where. */
export function Users() {
  const [params, setParams] = useSearchParams()
  const tab = TABS.find((t) => t === params.get('tab')) ?? 'people'
  const people = usePeople()
  const roles = useRoles()
  const permissions = usePermissions()
  const groups = useHostGroups()
  const userGroups = useUserGroups()
  const [dialog, setDialog] = useState<Dialog | null>(null)
  const close = () => setDialog(null)
  const failed = [roles, permissions, groups].find((q) => q.isError)
  const ready = roles.data && permissions.data && groups.data
  return (
    <div className="flex flex-col gap-4">
      <PageHeader
        title="Users and roles"
        detail="Who can sign in, what they may change, and at which sites."
        actions={
          ready &&
          (tab === 'groups' ? (
            <Button variant="primary" onClick={() => setDialog({ kind: 'new-group' })}>
              + User group
            </Button>
          ) : tab === 'roles' ? (
            <Button variant="primary" onClick={() => setDialog({ kind: 'new-role' })}>
              + Role
            </Button>
          ) : (
            <Button variant="primary" onClick={() => setDialog({ kind: 'add' })}>
              + Person
            </Button>
          ))
        }
      />
      <Tabs
        label="Users and roles"
        value={tab}
        onChange={(key) => setParams(key === 'people' ? {} : { tab: key }, { replace: true, flushSync: true })}
        items={[
          { key: 'people', label: 'People', count: people.data?.length },
          { key: 'roles', label: 'Roles', count: roles.data?.length },
          { key: 'groups', label: 'User groups', count: userGroups.data?.length },
        ]}
      >
        {tab === 'groups' ? (
          <UserGroupsTab onEdit={(group) => setDialog({ kind: 'edit-group', group })} />
        ) : failed ? (
          <ErrorState error={failed.error} what="the roles" onRetry={() => void Promise.all([roles.refetch(), permissions.refetch(), groups.refetch()])} />
        ) : !ready ? (
          <div className="h-80 animate-pulse rounded-xl bg-surface" />
        ) : tab === 'roles' ? (
          <RolesTab roles={roles.data} permissions={permissions.data} groups={groups.data} onEdit={(role) => setDialog({ kind: 'edit-role', role })} />
        ) : (
          <PeopleTab roles={roles.data} onEdit={(person) => setDialog({ kind: 'edit', person })} onDelete={(person) => setDialog({ kind: 'delete', person })} />
        )}
      </Tabs>
      {tab !== 'groups' && (
        <section className="rounded-lg light-edge bg-surface p-5 text-sm">
          <h2 className="font-semibold">Roles and sites</h2>
          <p className="mt-1.5 max-w-3xl text-muted">
            A role says <strong className="text-fg">what</strong> someone may change; their sites say <strong className="text-fg">where</strong>. Someone limited to the Annex works on problems there and never sees the hosts at HQ. With several
            roles, they may do what any of them allows.
          </p>
        </section>
      )}
      {ready && dialog?.kind === 'add' && <AddPerson roles={roles.data} onClose={close} />}
      {ready && dialog?.kind === 'edit' && (
        <EditPerson
          person={dialog.person}
          roles={roles.data}
          onClose={close}
          onPassword={() => setDialog({ kind: 'password', person: dialog.person })}
          onSecondStep={() => setDialog({ kind: 'second-step', person: dialog.person })}
        />
      )}
      {dialog?.kind === 'password' && <PasswordDialog person={dialog.person} onClose={close} />}
      {dialog?.kind === 'second-step' && <SecondStepDialog person={dialog.person} onClose={close} />}
      {dialog?.kind === 'delete' && <DeletePerson person={dialog.person} onClose={close} />}
      {ready && dialog?.kind === 'new-role' && <RoleDialog permissions={permissions.data} groups={groups.data} onClose={close} onDelete={close} />}
      {ready && dialog?.kind === 'edit-role' && <RoleDialog role={dialog.role} permissions={permissions.data} groups={groups.data} onClose={close} onDelete={() => setDialog({ kind: 'delete-role', role: dialog.role })} />}
      {dialog?.kind === 'new-group' && <UserGroupDialog onClose={close} />}
      {dialog?.kind === 'edit-group' && <UserGroupDialog group={dialog.group} onClose={close} />}
      {dialog?.kind === 'delete-role' && <DeleteRole role={dialog.role} onClose={close} />}
    </div>
  )
}
