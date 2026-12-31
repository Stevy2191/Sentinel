import { folderPath, type Folder } from '../inventory/queries'

export interface Place {
  /** The site's id, or none for folders in no site. */
  site: Folder | null
  label: string
  /** What can be chosen there, the site itself first. */
  folders: Array<{ id: number; label: string }>
}

const byName = new Intl.Collator('en-US', { numeric: true, sensitivity: 'base' }).compare

/** Folders by the site they are in, sites by name; those in no site come
 * first. `allow` leaves out what cannot be chosen. */
export function toPlaces(folders: Folder[], allow: (f: Folder) => boolean = () => true): Place[] {
  const sites = new Map(folders.filter((f) => f.site).map((f) => [f.id, f]))
  const inside = new Map<Folder | null, Folder[]>()
  for (const f of folders) {
    if (!allow(f)) continue
    // Someone limited to a folder does not see the site it is in.
    const site = (f.site_id !== null && sites.get(f.site_id)) || null
    inside.set(site, [...(inside.get(site) ?? []), f])
  }
  const all = [...sites.values()]
  const named = (s: Folder) => (all.some((o) => o !== s && o.name === s.name) ? folderPath(s) : s.name)
  const places = [...inside].map(([site, here]): Place => {
    if (!site) return { site, label: folders.some((f) => f.parent_id === null && !f.site) ? 'No site' : 'Other folders', folders: here.map((f) => ({ id: f.id, label: folderPath(f) })) }
    const below = here.filter((f) => f !== site).map((f) => ({ id: f.id, label: f.path.slice(site.path.length).join(' / ') || f.name }))
    return { site, label: named(site), folders: here.includes(site) ? [{ id: site.id, label: `Directly in ${site.name}` }, ...below] : below }
  })
  return places.sort((a, b) => Number(a.site !== null) - Number(b.site !== null) || byName(a.label, b.label))
}
