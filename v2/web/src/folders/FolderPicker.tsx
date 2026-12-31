import { useId } from 'react'
import type { Folder } from '../inventory/queries'
import { Select, cx } from '../ui'
import { toPlaces } from './places'

interface FolderPickerProps {
  folders: Folder[] | undefined
  /** A folder's id, or '' for `none`. */
  value: string
  onChange: (value: string) => void
  /** Of the menu with folders, and of the only one where there are no sites. */
  label?: string
  siteLabel?: string
  /** What choosing no folder means, where that is possible. */
  none?: string
  /** Leaves out folders that cannot be chosen. */
  allow?: (f: Folder) => boolean
  required?: boolean
  help?: string
  error?: string
  /** For a row of a table: the look of its menus, whose labels are only read out. */
  bare?: string
}

/** Where something goes: the site, then the folders at that site. Without
 * folders there, or without any sites, it is one menu. */
export function FolderPicker({ folders, value, onChange, label = 'Folder', siteLabel = 'Site', none, allow, required, help, error, bare }: FolderPickerProps) {
  const helpId = useId()
  const places = toPlaces(folders ?? [], allow)
  const at = places.findIndex((p) => p.folders.some((f) => String(f.id) === value))
  const here = places[at]
  const hasSites = places.some((p) => p.site)
  const options = (here ?? (hasSites ? undefined : places[0]))?.folders.map((f) => ({ value: String(f.id), label: f.label })) ?? []
  const empty = none === undefined ? [] : [{ value: '', label: none }]
  const menu = (name: string, now: string, choices: Array<{ value: string; label: string }>, pick: (v: string) => void, wrong?: string) =>
    bare === undefined ? (
      <div className="min-w-0 flex-1 basis-40">
        <Select label={name} required={required} value={now} onChange={(e) => pick(e.target.value)} options={choices} error={wrong} aria-describedby={help ? helpId : undefined} />
      </div>
    ) : (
      <select aria-label={name} required={required} className={cx(bare, 'min-w-0 flex-1 basis-36')} value={now} onChange={(e) => pick(e.target.value)}>
        {choices.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    )
  const toSite = (v: string) => onChange(v === '' ? '' : String(places[Number(v)]?.folders[0]?.id ?? ''))
  const menus = (
    <div className={cx('flex min-w-0 flex-wrap', bare === undefined ? 'gap-4' : 'w-full gap-2')}>
      {hasSites ? (
        <>
          {menu(siteLabel, here ? String(at) : '', [...empty, ...places.map((p, i) => ({ value: String(i), label: p.label }))], toSite, error)}
          {here && here.folders.length > 1 && menu(label, value, options, onChange)}
        </>
      ) : (
        menu(label, value, [...empty, ...options], onChange, error)
      )}
    </div>
  )
  if (!help) return menus
  return (
    <div className="space-y-1.5">
      {menus}
      <p id={helpId} className="text-xs text-muted">
        {help}
      </p>
    </div>
  )
}
