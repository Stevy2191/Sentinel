import { PAGES } from '../app/pages'
import { useMe } from '../auth/session'
import { Button } from '../ui'
import { grantLines, type HostGroup, type Permission, type Role } from './access'
import { Chip } from '../ui/Chip'

interface RolesTabProps {
  roles: Role[]
  permissions: Permission[]
  groups: HostGroup[]
  onEdit: (role: Role) => void
}

export function RolesTab({ roles, permissions, groups, onEdit }: RolesTabProps) {
  const me = useMe()
  return (
    <div className="overflow-x-auto rounded-xl border border-line bg-surface">
      <table className="w-full text-sm" aria-label="Roles">
        <thead className="text-left text-xs text-muted">
          <tr className="border-b border-line">
            <th className="py-2 pl-5 pr-3 font-medium">Role</th>
            <th className="px-3 py-2 font-medium">Can</th>
            <th className="px-3 py-2 font-medium">People</th>
            <th className="py-2 pr-5">
              <span className="sr-only">Change</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {roles.map((r) => (
            <tr key={r.id} className="border-b border-line/60 last:border-0">
              <td className="py-2.5 pl-5 pr-3">
                <span className="font-semibold">{r.name}</span> {r.built_in && <Chip kind="plain">Built-in</Chip>}
                {r.description && <span className="block text-muted">{r.description}</span>}
                {r.start_page && <span className="block text-muted">Start page: {PAGES.find((p) => p.path === r.start_page)?.title ?? r.start_page}</span>}
              </td>
              <td className="px-3 py-2.5">
                {grantLines(r, permissions, groups).map((line, i) => (
                  <span key={i} className="block">
                    {line}
                  </span>
                ))}
              </td>
              <td className="px-3 py-2.5 tabular-nums">{r.users}</td>
              <td className="py-2 pr-5 text-right">
                {(!r.admin || me.access.admin) && (
                  <Button size="sm" aria-label={`Edit ${r.name}`} onClick={() => onEdit(r)}>
                    Edit
                  </Button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
