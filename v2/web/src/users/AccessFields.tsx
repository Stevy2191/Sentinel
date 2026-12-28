import { useId } from 'react'
import { useFolders } from '../inventory/queries'
import { Checkbox } from '../ui'
import { foldersInside, type AccessDraft, type Role } from './access'

interface AccessFieldsProps {
  value: AccessDraft
  onChange: (value: AccessDraft) => void
  roles: Role[]
  /** Why it cannot be saved, once they tried. */
  problem?: string
}

/** What someone may do (roles) and where (sites). */
export function AccessFields({ value, onChange, roles, problem }: AccessFieldsProps) {
  const name = useId()
  const folders = useFolders()
  const admin = roles.some((r) => r.admin && value.roles.includes(r.id))
  const picked = value.scope ?? []
  const inside = foldersInside(folders.data ?? [], picked)
  const toggle = (ids: number[], id: number) => (ids.includes(id) ? ids.filter((x) => x !== id) : [...ids, id])
  return (
    <>
      <fieldset className="space-y-2">
        <legend className="mb-1 text-sm font-medium">Roles: what they can do</legend>
        {roles.map((r) => (
          <Checkbox key={r.id} label={r.name} help={r.description || undefined} checked={value.roles.includes(r.id)} onChange={() => onChange({ ...value, roles: toggle(value.roles, r.id) })} />
        ))}
      </fieldset>
      <fieldset className="space-y-2 text-sm">
        <legend className="mb-1 font-medium">Sites: where they can do it</legend>
        {admin ? (
          <p className="text-muted">Administrators always see every site.</p>
        ) : (
          <>
            <label className="flex items-center gap-2">
              <input type="radio" name={name} className="h-4 w-4 accent-brand" checked={value.scope === null} onChange={() => onChange({ ...value, scope: null })} />
              Every site
            </label>
            <label className="flex items-center gap-2">
              <input type="radio" name={name} className="h-4 w-4 accent-brand" checked={value.scope !== null} onChange={() => onChange({ ...value, scope: [] })} />
              Only some sites or folders
            </label>
            {value.scope !== null && (
              <div role="group" aria-label="Sites and folders" className="max-h-52 space-y-1.5 overflow-y-auto rounded-md border border-line p-3">
                {(folders.data ?? [])
                  .filter((f) => f.parent_id !== null)
                  .map((f) => (
                    <label key={f.id} className="flex items-center gap-2">
                      <input
                        type="checkbox"
                        className="h-4 w-4 accent-brand"
                        checked={picked.includes(f.id) || inside.has(f.id)}
                        disabled={inside.has(f.id)}
                        onChange={() => onChange({ ...value, scope: toggle(picked, f.id) })}
                      />
                      <span>
                        {f.path.length > 1 && <span className="text-muted">{f.path.slice(0, -1).join(' / ')} / </span>}
                        {f.name}
                      </span>
                      {inside.has(f.id) && <span className="text-xs text-muted">included</span>}
                    </label>
                  ))}
                {folders.data?.length === 1 && <p className="text-muted">There are no sites or folders yet.</p>}
              </div>
            )}
          </>
        )}
      </fieldset>
      {problem && (
        <p role="alert" className="text-sm text-crit">
          {problem}
        </p>
      )}
    </>
  )
}
