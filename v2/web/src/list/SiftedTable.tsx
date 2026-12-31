import { EmptyState } from '../feedback/EmptyState'
import { Button, Table, type SortState, type TableProps } from '../ui'
import { SiftBar } from './SiftBar'
import { groupIn, type Facet } from './sift'
import { useSifted, type Sifted, type SiftedOptions } from './use-sifted'

type Shown<T> = Omit<TableProps<T>, 'groups' | 'order' | 'initialSort'> & {
  facets?: ReadonlyArray<Facet<T>>
  /** In the search box: what it looks at. */
  placeholder: string
}

interface SiftedTableProps<T> extends Shown<T> {
  /** What the search looks at; or `fits`, which decides by itself. */
  search?: SiftedOptions<T>['search']
  fits?: SiftedOptions<T>['fits']
  /** The order until someone picks a column. */
  usual?: SortState
}

const NO_FACETS: ReadonlyArray<Facet<never>> = []

/** A `Table` with a search box, filters and "Group by" above it. What people
 * choose is in the address, so a page shows one of these at a time.
 * `facets`, `search`, `fits` and `usual` must not change between renders. */
export function SiftedTable<T>({ search, fits, usual, facets = NO_FACETS as ReadonlyArray<Facet<T>>, ...props }: SiftedTableProps<T>) {
  const list = useSifted({ rows: props.rows, columns: props.columns, facets, search, fits, usual })
  return <SiftedView {...props} facets={facets} list={list} />
}

/** The same for a page that needs to know what is shown (`useSifted`), such as
 * for its export. `rows` are all of them. */
export function SiftedView<T>({ list, facets = [], placeholder, rows, empty, ...table }: Shown<T> & { list: Sifted<T> }) {
  const by = facets.find((f) => f.key === list.group)
  const groups = by && [...new Map(list.matching.map((r) => [groupIn(by, r).key, groupIn(by, r).name]))].map(([key, name]) => ({ key, title: name, has: (r: T) => groupIn(by, r).key === key }))
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      {(rows.length > 1 || list.on) && <SiftBar label={`Filter: ${table.label}`} placeholder={placeholder} bar={list.bar} />}
      <div className="min-h-0 flex-1">
        <Table
          {...table}
          rows={list.matching}
          groups={groups}
          order={{ sort: list.table.sort, onSort: list.bar.sortBy, onHeader: list.table.onSort }}
          empty={list.on && rows.length > 0 ? <EmptyState title="Nothing matches" action={<Button onClick={list.clear}>Clear the filters</Button>} /> : empty}
        />
      </div>
    </div>
  )
}
