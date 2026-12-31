// Sorts, searches, filters and groups a list that is all in the page. Lists
// that the server pages (Hosts, Services) ask the server instead.
import { sortRows, type SortState } from '../ui'

type Value = string | number | null | undefined

export interface Named {
  key: string
  name: string
  /** Where it comes among the others, when not by name. */
  order?: number
}

/** Something that a list can be filtered and grouped by, such as the site. */
export interface Facet<T> {
  key: string
  /** As in "Site". */
  label: string
  /** What a row has of it: null when it has none, or several, such as roles.
   * With several, nobody can group by it. */
  of: (row: T) => Named | Named[] | null
  /** What to call having none, as in "No site". */
  none?: string
}

export interface FacetOption {
  value: string
  name: string
  /** Rows that have it, among those that everything else lets through. */
  rows: number
}

/** The rows that have none of it. No id is this. */
export const NONE = '-'

function allIn<T>(f: Facet<T>, row: T): Named[] {
  const has = f.of(row)
  if (Array.isArray(has) ? has.length > 0 : has) return [has].flat() as Named[]
  return [{ key: NONE, name: f.none ?? 'None' }]
}
/** The one a row is grouped under. */
export const groupIn = <T,>(f: Facet<T>, row: T) => allIn(f, row)[0] as Named
const keyIn = <T,>(f: Facet<T>, row: T) => groupIn(f, row).key

/** Whether a list can be grouped by it: no row has several. */
export const canGroup = <T,>(f: Facet<T>, rows: T[]) => !rows.some((r) => Array.isArray(f.of(r)))

export interface Sifting<T> {
  /** What the search looks at. */
  search?: (row: T) => Array<string | null | undefined>
  /** Instead of `search`, for a list that knows better what a text means. */
  fits?: (row: T, q: string) => boolean
  facets: ReadonlyArray<Facet<T>>
  /** Each word must be somewhere in the row. */
  q: string
  /** The chosen value of each facet; empty for any. */
  chosen: Readonly<Record<string, string>>
}

const words = (q: string) => q.toLowerCase().split(/\s+/).filter(Boolean)

function fits<T>(row: T, s: Sifting<T>, asked: string[], except?: string): boolean {
  if (s.facets.some((f) => f.key !== except && s.chosen[f.key] && !allIn(f, row).some((v) => v.key === s.chosen[f.key]))) return false
  if (asked.length === 0) return true
  if (s.fits) return s.fits(row, s.q)
  const text = (s.search?.(row) ?? []).filter(Boolean).join('\n').toLowerCase()
  return asked.every((w) => text.includes(w))
}

/** The rows that the search and the filters let through. */
export function sift<T>(rows: T[], s: Sifting<T>): T[] {
  const asked = words(s.q)
  return rows.filter((r) => fits(r, s, asked))
}

/** What one facet can be set to, by name. The chosen one stays, even with no rows left. */
export function optionsOf<T>(rows: T[], s: Sifting<T>, facet: Facet<T>): FacetOption[] {
  const asked = words(s.q)
  const all = new Map<string, FacetOption & Named>()
  for (const row of rows) {
    const counts = fits(row, s, asked, facet.key)
    for (const has of allIn(facet, row)) {
      const value = has.key
      if (!counts && value !== s.chosen[facet.key]) continue
      const o = all.get(value) ?? { ...has, value, rows: 0 }
      if (counts) o.rows += 1
      all.set(value, o)
    }
  }
  return lastNone([...all.values()], (o) => o).map(({ value, name, rows }) => ({ value, name, rows }))
}

/** By name or their own order, and what has none at the end. */
function lastNone<T>(all: T[], of: (t: T) => Named): T[] {
  return sortRows(all, (t) => (of(t).key === NONE ? null : (of(t).order ?? of(t).name)), 'asc')
}

/** Sorted, and with the rows of a group together, the groups by name. */
export function arrange<T>(rows: T[], value: ((row: T) => Value) | undefined, sort: SortState | null, group?: Facet<T>): T[] {
  const sorted = value && sort ? sortRows(rows, value, sort.dir) : rows
  if (!group) return sorted
  const parts = new Map<string, T[]>()
  for (const r of sorted) {
    const k = keyIn(group, r)
    const part = parts.get(k)
    if (part) part.push(r)
    else parts.set(k, [r])
  }
  return lastNone([...parts], ([, p]) => groupIn(group, p[0] as T)).flatMap(([, p]) => p)
}

/** Whether the rows differ in it. */
export function varies<T>(rows: T[], f: Facet<T>): boolean {
  const same = (r: T) => allIn(f, r).map((v) => v.key).join()
  return rows.some((r) => same(r) !== same(rows[0] as T))
}

/** Rows in each group, by its key. */
export function sizes<T>(rows: T[], group: Facet<T>): Map<string, number> {
  const out = new Map<string, number>()
  for (const r of rows) out.set(keyIn(group, r), (out.get(keyIn(group, r)) ?? 0) + 1)
  return out
}
