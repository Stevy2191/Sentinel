import type { TagGroup } from '../inventory/queries'

/** A choice being edited; new ones have no id yet. */
export interface ChoiceDraft {
  /** Tells rows apart. */
  row: number
  id: number | null
  name: string
  builtIn: boolean
}

export const toDrafts = (group?: TagGroup): ChoiceDraft[] => (group?.choices ?? []).map((c, row) => ({ row, id: c.id, name: c.name, builtIn: c.built_in !== null }))

/** The choices to save, in order. Empty rows are ones nobody filled in. */
export const fromDrafts = (drafts: ChoiceDraft[]) => drafts.filter((d) => d.name.trim() !== '').map((d) => ({ id: d.id, name: d.name.trim() }))

/** The rows with one moved up or down a place. */
export function movedRow(drafts: ChoiceDraft[], row: number, by: -1 | 1): ChoiceDraft[] {
  const at = drafts.findIndex((d) => d.row === row)
  const other = drafts[at + by]
  const one = drafts[at]
  if (!one || !other) return drafts
  return drafts.map((d, i) => (i === at ? other : i === at + by ? one : d))
}

/** Whether a group answers a search by its name, purpose or a choice. */
export function groupMatches(group: TagGroup, query: string): boolean {
  const text = [group.name, group.description, ...group.choices.map((c) => c.name)].join(' ').toLowerCase()
  return query.trim().toLowerCase().split(/\s+/).every((w) => text.includes(w))
}
