// Sorts, searches, filters and groups a list that is all in the page. Lists
// that the server pages (Hosts, Services) ask the server instead.
import { sortRows, type SortState } from '../ui'

type Value = string | number | null | undefined

/** Something that a list can be filtered and grouped by, such as the site. */
export interface Facet<T> {
  key: string
  /** As in "Site". */
  label: string
  /** What a row has of it; null when it has none. */
  of: (row: T) => { key: string; name: string } | null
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

const keyIn = <T,>(f: Facet<T>, row: T) => f.of(row)?.key ?? NONE
const nameIn = <T,>(f: Facet<T>, row: T) => f.of(row)?.name ?? f.none ?? 'None'

export interface Sifting<T> {
  /** What the search looks at. */
  search: (row: T) => Array<string | null | undefined>
  facets: ReadonlyArray<Facet<T>>
  /** Each word must be somewhere in the row. */
  q: string
  /** The chosen value of each facet; empty for any. */
  chosen: Readonly<Record<string, string>>
}

const words = (q: string) => q.toLowerCase().split(/\s+/).filter(Boolean)

function fits<T>(row: T, s: Sifting<T>, asked: string[], except?: string): boolean {
  if (s.facets.some((f) => f.key !== except && s.chosen[f.key] && s.chosen[f.key] !== keyIn(f, row))) return false
  if (asked.length === 0) return true
  const text = s.search(row).filter(Boolean).join('\n').toLowerCase()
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
  const all = new Map<string, FacetOption>()
  for (const row of rows) {
    const value = keyIn(facet, row)
    const counts = fits(row, s, asked, facet.key)
    if (!counts && value !== s.chosen[facet.key]) continue
    const o = all.get(value) ?? { value, name: nameIn(facet, row), rows: 0 }
    if (counts) o.rows += 1
    all.set(value, o)
  }
  return lastNone([...all.values()], (o) => o.value, (o) => o.name)
}

/** By name, and what has none at the end. */
function lastNone<T>(all: T[], key: (t: T) => string, name: (t: T) => string): T[] {
  return sortRows(all, (t) => (key(t) === NONE ? null : name(t)), 'asc')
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
  return lastNone([...parts], ([k]) => k, ([, p]) => nameIn(group, p[0] as T)).flatMap(([, p]) => p)
}

/** Rows in each group, by its key. */
export function sizes<T>(rows: T[], group: Facet<T>): Map<string, number> {
  const out = new Map<string, number>()
  for (const r of rows) out.set(keyIn(group, r), (out.get(keyIn(group, r)) ?? 0) + 1)
  return out
}

export const groupIn = <T,>(f: Facet<T>, row: T) => ({ key: keyIn(f, row), name: nameIn(f, row) })
