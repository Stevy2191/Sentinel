import { useId, useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { PAGES } from '../app/pages'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { Button, Modal, Select, TextInput } from '../ui'
import type { Grant, HostGroup, Permission, Role } from './access'
import { Confirm } from '../feedback/Confirm'

interface RoleDialogProps {
  role?: Role
  permissions: Permission[]
  groups: HostGroup[]
  onClose: () => void
  onDelete: () => void
}

/** A new role, or changes to one. Of a built-in role, only the start page. */
export function RoleDialog({ role, permissions, groups, onClose, onDelete }: RoleDialogProps) {
  const client = useQueryClient()
  const guard = useStepUp()
  const [name, setName] = useState(role?.name ?? '')
  const [description, setDescription] = useState(role?.description ?? '')
  const [grants, setGrants] = useState(() => (role && role.grants.length > 0 ? role.grants : [{ permissions: [], everywhere: true, host_groups: [] }]).map((g, row) => ({ ...g, row })))
  const [startPage, setStartPage] = useState(role?.start_page ?? '')
  const rows = useRef(grants.length)
  const builtIn = role?.built_in ?? false
  const given = grants.filter((g) => g.permissions.length > 0).map(({ permissions, everywhere, host_groups }) => ({ permissions, everywhere, host_groups }))
  // Only pages the role lets people open.
  const pages = PAGES.filter((p) => p.group && p.path !== '/' && (role?.admin || (!p.admin && (!p.permission || given.some((g) => g.permissions.includes(p.permission ?? ''))))))
  const opens = pages.some((p) => p.path === startPage) ? startPage : ''
  const signsOut = role && role.users > 0 && (name !== role.name || description !== role.description || JSON.stringify(given) !== JSON.stringify(role.grants))
  const save = useMutation({
    mutationFn: () => {
      const body = { name, description, grants: given, start_page: opens || null }
      return guard(() => (role ? api('PUT', `/roles/${role.id}`, body) : api('POST', '/roles', body)))
    },
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      size={builtIn ? undefined : 'lg'}
      title={role ? `Edit ${role.name}` : 'Your own role'}
      description={builtIn ? 'What a built-in role allows cannot be changed.' : 'Everyone can see what is in their sites. A role adds what they may change.'}
      footer={
        <>
          {role && !builtIn && (
            <Button className="mr-auto" onClick={onDelete}>
              Delete…
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="role" busy={save.isPending}>
            {role ? 'Save' : 'Add role'}
          </Button>
        </>
      }
    >
      <form
        id="role"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        {!builtIn && (
          <>
            <TextInput label="Name" required maxLength={64} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name')} />
            <TextInput label="What it is for" maxLength={500} value={description} onChange={(e) => setDescription(e.target.value)} error={fieldError(save.error, 'description')} />
            {grants.map((g, i) => (
              <GrantFields
                key={g.row}
                title={grants.length === 1 ? 'They can' : `They can (${i + 1})`}
                grant={g}
                permissions={permissions}
                groups={groups}
                onChange={(next) => setGrants(grants.map((x) => (x.row === g.row ? { ...next, row: g.row } : x)))}
                onRemove={grants.length > 1 ? () => setGrants(grants.filter((x) => x.row !== g.row)) : undefined}
              />
            ))}
            {groups.length > 0 && (
              <Button size="sm" onClick={() => setGrants([...grants, { permissions: [], everywhere: false, host_groups: [], row: rows.current++ }])}>
                + More, on other hosts
              </Button>
            )}
          </>
        )}
        <Select
          label="Start page"
          help="Opens after signing in, unless someone picked their own on their profile."
          value={opens}
          onChange={(e) => setStartPage(e.target.value)}
          options={[{ value: '', label: 'Overview' }, ...pages.map((p) => ({ value: p.path, label: p.title }))]}
          error={fieldError(save.error, 'start_page')}
        />
        {signsOut && <p className="text-sm text-muted">{role.users === 1 ? 'The person' : `The ${role.users} people`} with this role will have to sign in again.</p>}
        <FormError error={save.error} shown={['name', 'description', 'start_page']} />
      </form>
    </Modal>
  )
}

interface GrantFieldsProps {
  title: string
  grant: Grant
  permissions: Permission[]
  groups: HostGroup[]
  onChange: (grant: Grant) => void
  onRemove?: () => void
}

function GrantFields({ title, grant, permissions, groups, onChange, onRemove }: GrantFieldsProps) {
  const name = useId()
  const limit = () => onChange({ permissions: grant.permissions.filter((k) => permissions.find((p) => p.key === k)?.on_hosts), everywhere: false, host_groups: grant.host_groups })
  return (
    <fieldset className="rounded-lg border border-line p-4 text-sm">
      <legend className="px-1 font-medium">{title}</legend>
      <div className="grid gap-x-6 gap-y-3 sm:grid-cols-2">
        {permissions.map((p) => {
          const blocked = !grant.everywhere && !p.on_hosts
          return (
            <label key={p.key} className={`flex items-start gap-2 ${blocked ? 'opacity-50' : ''}`}>
              <input
                type="checkbox"
                className="mt-0.5 h-4 w-4 shrink-0 accent-brand"
                disabled={blocked}
                checked={grant.permissions.includes(p.key)}
                onChange={(e) => onChange({ ...grant, permissions: e.target.checked ? [...grant.permissions, p.key] : grant.permissions.filter((k) => k !== p.key) })}
              />
              <span>
                {p.name}
                <span className="block text-xs text-muted">{blocked ? 'Only possible everywhere' : p.description}</span>
              </span>
            </label>
          )
        })}
      </div>
      {(groups.length > 0 || !grant.everywhere) && (
        <div className="mt-4 space-y-2 border-t border-line pt-3">
          <label className="flex items-center gap-2">
            <input type="radio" name={name} className="h-4 w-4 accent-brand" checked={grant.everywhere} onChange={() => onChange({ ...grant, everywhere: true, host_groups: [] })} />
            Everywhere in their sites
          </label>
          <label className="flex items-center gap-2">
            <input type="radio" name={name} className="h-4 w-4 accent-brand" checked={!grant.everywhere} onChange={limit} />
            Only on some host groups
          </label>
          {!grant.everywhere && (
            <div role="group" aria-label="Host groups" className="flex flex-wrap gap-x-5 gap-y-2 pl-6">
              {groups.map((h) => (
                <label key={h.id} className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    className="h-4 w-4 accent-brand"
                    checked={grant.host_groups.includes(h.id)}
                    onChange={(e) => onChange({ ...grant, host_groups: e.target.checked ? [...grant.host_groups, h.id] : grant.host_groups.filter((id) => id !== h.id) })}
                  />
                  {h.name}
                </label>
              ))}
            </div>
          )}
        </div>
      )}
      {onRemove && (
        <Button size="sm" variant="ghost" className="mt-3" onClick={onRemove}>
          Remove this part
        </Button>
      )}
    </fieldset>
  )
}

export function DeleteRole({ role, onClose }: { role: Role; onClose: () => void }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const remove = useMutation({
    mutationFn: () => guard(() => api('DELETE', `/roles/${role.id}`)),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['roles'] })
      onClose()
    },
  })
  return (
    <Confirm title={`Delete ${role.name}?`} action="Delete role" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
      {role.users === 0 ? 'Nobody has it.' : 'Someone still has it: give them another role first.'} This cannot be undone.
    </Confirm>
  )
}
