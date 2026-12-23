import type { Folder } from '../inventory/queries'

export interface Branch {
  folder: Folder
  children: Branch[]
}

/** The folders as a tree, by name. Someone limited to some sites sees those
 * at the top, since the folders above are not theirs to see. */
export function toTree(folders: Folder[]): Branch[] {
  const known = new Set(folders.map((f) => f.id))
  const below = new Map<number | null, Folder[]>()
  for (const f of folders) {
    const parent = f.parent_id !== null && known.has(f.parent_id) ? f.parent_id : null
    below.set(parent, [...(below.get(parent) ?? []), f])
  }
  const branches = (parent: number | null): Branch[] =>
    (below.get(parent) ?? []).sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true })).map((folder) => ({ folder, children: branches(folder.id) }))
  return branches(null)
}

/** The folder and those above it, nearest first. */
export function chain(folders: Folder[], id: number): Folder[] {
  const byId = new Map(folders.map((f) => [f.id, f]))
  const out: Folder[] = []
  for (let f = byId.get(id); f && !out.includes(f); f = f.parent_id === null ? undefined : byId.get(f.parent_id)) out.push(f)
  return out
}

/** Folders this one can go into: not itself, nothing below it, and for one
 * that is or holds a site, nothing inside a site. */
export function moveTargets(folders: Folder[], folder: Folder): Folder[] {
  const inside = (f: Folder) => chain(folders, f.id).some((c) => c.id === folder.id)
  const holdsSite = folders.some((f) => f.site && inside(f))
  return folders.filter((f) => f.id !== folder.parent_id && !inside(f) && !(holdsSite && f.site_id !== null))
}

export interface FolderTag {
  group_id: number
  group: string
  choice_id: number
  choice: string
}

export interface TagHere extends FolderTag {
  /** The folder that sets it. */
  from: Folder
}

/** Each group's tag for hosts in a folder, given the tags of the folder and
 * those above it, nearest first. */
export function inheritedTags(levels: Array<{ folder: Folder; tags: FolderTag[] }>): TagHere[] {
  const out = new Map<number, TagHere>()
  for (const { folder, tags } of levels) for (const t of tags) if (!out.has(t.group_id)) out.set(t.group_id, { ...t, from: folder })
  return [...out.values()].sort((a, b) => a.group_id - b.group_id)
}
