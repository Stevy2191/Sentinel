import { ListSort, type SortableColumn } from './DataTable'
import { FilterBar, SearchFilter, SelectFilter } from './Filters'
import { NOTHING, type SiftBarState } from './use-sifted'

/** The row above a list that is all in the page: search, filters and "Group
 * by". A filter that every row has the same of is left out. */
export function SiftBar<T>({ label, placeholder, bar, columns }: { label: string; placeholder: string; bar: SiftBarState; columns?: SortableColumn<T>[] }) {
  const facets = bar.facets.filter((f) => f.chosen || f.varies)
  const groups = [...bar.facets.filter((f) => f.groups && (f.varies || f.key === bar.group)).map((f) => ({ value: f.key, label: f.label.toLowerCase() })), { value: NOTHING, label: 'nothing' }]
  return (
    <FilterBar label={label} on={facets.filter((f) => f.chosen).length} search={<SearchFilter value={bar.q} onChange={(q) => bar.set({ q })} placeholder={placeholder} />}>
      {facets.map((f) => (
        <SelectFilter key={f.key} label={f.label} value={f.chosen} onChange={(v) => bar.set({ [f.key]: v })} options={f.options.map((o) => ({ value: o.value, label: `${o.name} (${o.rows.toLocaleString('en-US')})` }))} />
      ))}
      {groups.length > 1 && (
        <SelectFilter
          label="Group by"
          none={groups.find((g) => g.value === bar.usualGroup)?.label}
          value={bar.group === bar.usualGroup ? '' : bar.group}
          onChange={(group) => bar.set({ group })}
          options={groups.filter((g) => g.value !== bar.usualGroup)}
        />
      )}
      {columns && <ListSort columns={columns} sort={bar.sort} onSort={bar.sortBy} />}
    </FilterBar>
  )
}
