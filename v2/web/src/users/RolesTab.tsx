import { PAGES } from '../app/pages'
import { useMe } from '../auth/session'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { Button, type Column } from '../ui'
import { grantLines, type HostGroup, type Permission, type Role } from './access'
import { Chip } from '../ui/Chip'

interface RolesTabProps {
  roles: Role[]
  permissions: Permission[]
  groups: HostGroup[]
  onEdit: (role: Role) => void
}

const FACETS: Facet<Role>[] = [
  { key: 'made', label: 'Made by', of: (r) => (r.built_in ? { key: 'sentinel', name: 'Built-in' } : { key: 'you', name: 'Yours' }) },
  { key: 'used', label: 'People', of: (r) => (r.users > 0 ? { key: 'yes', name: 'With people' } : { key: 'no', name: 'Without' }) },
]
const SEARCH = (r: Role) => [r.name, r.description]

export function RolesTab({ roles, permissions, groups, onEdit }: RolesTabProps) {
  const me = useMe()
  const columns: Column<Role>[] = [
    {
      key: 'name',
      header: 'Role',
      sortValue: (r) => r.name,
      render: (r) => (
        <>
          <span className="font-semibold">{r.name}</span> {r.built_in && <Chip kind="plain">Built-in</Chip>}
          {r.description && <span className="block text-muted">{r.description}</span>}
          {r.start_page && <span className="block text-muted">Start page: {PAGES.find((p) => p.path === r.start_page)?.title ?? r.start_page}</span>}
        </>
      ),
    },
    {
      key: 'can',
      header: 'Can',
      render: (r) =>
        grantLines(r, permissions, groups).map((line, i) => (
          <span key={i} className="block">
            {line}
          </span>
        )),
    },
    { key: 'people', header: 'People', sortValue: (r) => r.users, render: (r) => <span className="tabular-nums">{r.users}</span> },
    {
      key: 'edit',
      header: '',
      align: 'right',
      render: (r) =>
        (!r.admin || me.access.admin) && (
          <Button size="sm" aria-label={`Edit ${r.name}`} onClick={() => onEdit(r)}>
            Edit
          </Button>
        ),
    },
  ]
  return <SiftedTable label="Roles" columns={columns} rows={roles} rowKey={(r) => String(r.id)} facets={FACETS} search={SEARCH} placeholder="Role" />
}
