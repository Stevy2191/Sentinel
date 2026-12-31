import { Fragment, useRef, type ReactNode } from 'react'
import { useKeys } from '../app/keys'
import { ErrorState } from '../feedback/ErrorState'
import { Button, Checkbox, ColumnEdge, PhoneSort, Popover, cx, useColumnWidths, useNarrow, type SortState } from '../ui'
import { PAGE_SIZE } from './list-state'

export interface DataColumn<T> {
  key: string
  header: string
  render: (row: T) => ReactNode
  /** The server can sort by it; the key is what it calls the column. */
  sortable?: boolean
  /** What `useSifted` sorts by, for a list that is all in the page. */
  value?: (row: T) => string | number | null | undefined
  /** Always shown. */
  fixed?: boolean
  /** Its link is what Enter opens; else the row's first link. */
  opens?: boolean
  /** Tailwind classes for the cells, such as a width. */
  className?: string
  /** Where it goes on a phone, where a row is a card: its heading, the badge
   * beside that, a line without its name, or small with others on one line.
   * Without it, a line with its name in front. */
  phone?: 'title' | 'mark' | 'line' | 'small'
  /** Has nothing to say about this row, so its card leaves it out. */
  blank?: (row: T) => boolean
}

/** What `ListSort` needs of a column. */
export type SortableColumn<T> = Pick<DataColumn<T>, 'key' | 'header' | 'sortable' | 'value'>

export interface RowGroup {
  key: number | string
  name: ReactNode
  /** Beside the name, in gray. */
  about?: ReactNode
  /** Rows in it, on all pages. */
  total: number | null
}

export interface Selection {
  selected: ReadonlySet<number>
  onChange: (selected: ReadonlySet<number>) => void
  /** Names a row's box for screen readers. */
  nameOf: (key: number) => string
}

export interface DataTableProps<T> {
  /** Names the list, as in "Hosts". */
  label: string
  /** What rows are called, for the count: "hosts". */
  noun: string
  columns: DataColumn<T>[]
  hidden: readonly string[]
  rows: T[] | undefined
  total: number | undefined
  rowKey: (row: T) => number
  sort: SortState | null
  onSort: (key: string) => void
  page: number
  onPage: (page: number) => void
  error: unknown
  onRetry: () => void
  /** The rows on screen belong to the filters before these. */
  stale?: boolean
  /** Rows under headings: which one a row belongs to. The server keeps them together. */
  groupOf?: (row: T) => RowGroup
  /** Lets people tick rows. */
  selection?: Selection
  /** Buttons at the right of the footer. */
  actions?: ReactNode
  /** As many rows as fit: they are lower, and there is a footer only when it
   * has something to say. For a page that shows the count elsewhere. */
  compact?: boolean
  /** Nothing matches: say why, and what to do. */
  empty: ReactNode
}

/**
 * A list the server pages, sorts and filters. It fills the height it is
 * given, always says how many rows there are in all (#51), and turns into
 * cards on a phone, where the page scrolls instead of the list. For short lists that are all in the page, use `Table`.
 */
export function DataTable<T>(props: DataTableProps<T>) {
  const { columns, hidden, rows, total, page, onPage, error, onRetry, stale, empty, label, noun, actions, compact } = props
  const narrow = useNarrow()
  /** On a phone the footer follows along with what the ticked rows need. */
  const acting = narrow && Boolean(props.selection?.selected.size)
  const shown = columns.filter((c) => c.fixed || !hidden.includes(c.key))
  // Rows already on screen stay there when an update fails; the note in the
  // footer says so.
  if (error && !rows) {
    return (
      <div className="rounded-lg md:h-full bg-surface light-edge">
        <ErrorState error={error} what="the list" onRetry={onRetry} full />
      </div>
    )
  }
  const pages = Math.max(1, Math.ceil((total ?? 0) / PAGE_SIZE))
  const first = (page - 1) * PAGE_SIZE + 1
  // Not while it loads: a footer that comes and goes moves the list.
  const quiet = compact && !error && !acting && pages === 1 && page === 1
  return (
    <div className={narrow ? undefined : 'flex h-full min-h-0 flex-col rounded-lg bg-surface light-edge'}>
      <div aria-busy={!rows || stale || undefined} className={cx('transition-opacity', !narrow && 'min-h-0 flex-1 overflow-auto', stale && 'opacity-60')}>
        {narrow ? <Cards {...props} columns={shown} /> : <Rows {...props} columns={shown} />}
        {rows?.length === 0 && empty}
      </div>
      <footer
        className={cx(
          quiet ? 'sr-only' : 'flex flex-wrap items-center gap-x-4 gap-y-2 text-sm text-muted',
          quiet ? undefined : !narrow ? 'border-t border-line px-4 py-2' : acting ? 'sticky -bottom-4 z-10 -mx-4 -mb-4 mt-3 border-t border-line bg-surface px-4 py-3' : 'px-1 pt-3',
        )}
      >
        <span role="status" className={cx('tabular-nums', acting && 'sr-only')}>
          {!rows || total === undefined
            ? 'Loading…'
            : rows.length === 0
              ? `0 of ${total.toLocaleString('en-US')} ${noun}`
              : `${first.toLocaleString('en-US')}–${(first + rows.length - 1).toLocaleString('en-US')} of ${total.toLocaleString('en-US')} ${noun}`}
        </span>
        {Boolean(error) && (
          <span className="text-warn">
            <span aria-hidden>▲ </span>Could not update.{' '}
            <button type="button" onClick={onRetry} className="underline hover:text-fg">
              Try again
            </button>
          </span>
        )}
        <div className={cx('ml-auto flex flex-wrap items-center gap-2', acting ? 'w-full justify-between gap-x-1' : 'justify-end')}>
          {pages > 1 && !acting && (
            <nav aria-label={`Pages of ${label}`} className="flex items-center gap-2">
              <Button size="sm" disabled={page <= 1} onClick={() => onPage(Math.min(page - 1, pages))}>
                Previous
              </Button>
              <span className="tabular-nums">
                Page {page} of {pages}
              </span>
              <Button size="sm" disabled={page >= pages} onClick={() => onPage(page + 1)}>
                Next
              </Button>
            </nav>
          )}
          {actions}
        </div>
      </footer>
    </div>
  )
}

function Rows<T>({ columns, rows, rowKey, label, sort, onSort, groupOf, selection, compact }: DataTableProps<T>) {
  const pad = compact ? 'py-1.5' : 'py-2'
  const keys = rows?.map(rowKey) ?? []
  const all = keys.length > 0 && keys.every((k) => selection?.selected.has(k))
  const some = keys.some((k) => selection?.selected.has(k))
  const pick = (which: number[], on: boolean) => {
    const next = new Set(selection?.selected)
    for (const k of which) {
      if (on) next.add(k)
      else next.delete(k)
    }
    selection?.onChange(next)
  }
  const body = useRef<HTMLTableSectionElement>(null)
  const table = useColumnWidths(label)
  const move = (by: 1 | -1) => {
    const all = [...(body.current?.querySelectorAll<HTMLElement>('tr[data-row]') ?? [])]
    const at = all.findIndex((r) => r.contains(document.activeElement))
    const next = all[at < 0 ? 0 : Math.max(0, Math.min(all.length - 1, at + by))]
    next?.focus()
  }
  useKeys({
    j: () => move(1),
    k: () => move(-1),
  })
  return (
    <table ref={table} className="one-line w-full border-collapse text-sm" aria-label={label}>
      <thead className="sticky top-0 z-10 bg-surface">
        <tr>
          {selection && (
            <th scope="col" className="w-10 border-b border-line pl-4">
              <input
                type="checkbox"
                aria-label="Select every row on this page"
                checked={all}
                ref={(el) => {
                  if (el) el.indeterminate = some && !all
                }}
                onChange={() => pick(keys, !all)}
                className="h-4 w-4 align-middle accent-brand"
              />
            </th>
          )}
          {columns.map((c) => {
            const active = sort?.key === c.key
            return (
              <th
                key={c.key}
                scope="col"
                data-col={c.key}
                data-fixed={c.header ? undefined : ''}
                aria-label={c.header || undefined}
                aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : undefined}
                className={cx('whitespace-nowrap border-b border-line px-3 xl:px-4 text-left font-medium text-muted', compact ? 'py-2' : 'py-2.5', c.className)}
              >
                {c.sortable || c.value ? (
                  <button type="button" onClick={() => onSort(c.key)} className="inline-flex group items-center gap-1 hover:text-fg">
                    {c.header}
                    <span aria-hidden className={active ? 'text-fg' : 'opacity-0 group-hover:opacity-50'}>
                      {active && sort.dir === 'desc' ? '▼' : '▲'}
                    </span>
                  </button>
                ) : (
                  c.header
                )}
                {c.header && <ColumnEdge of={c.header} />}
              </th>
            )
          })}
        </tr>
      </thead>
      <tbody ref={body}>
        {rows
          ? rows.map((row, i) => (
              <Fragment key={rowKey(row)}>
              {groupOf && <GroupRow group={groupOf(row)} above={i > 0 ? groupOf(rows[i - 1]!) : undefined} span={columns.length + (selection ? 1 : 0)} />}
              <tr
                data-row={rowKey(row)}
                tabIndex={-1}
                onKeyDown={(e) => {
                  if (e.target !== e.currentTarget) return
                  if (e.key === 'Enter') (e.currentTarget.querySelector<HTMLElement>('[data-open] a') ?? e.currentTarget.querySelector<HTMLElement>('a'))?.click()
                  if (e.key === ' ' && selection) {
                    e.preventDefault()
                    pick([rowKey(row)], !selection.selected.has(rowKey(row)))
                  }
                }}
                className={cx('scroll-mt-12 border-b border-line/60 hover:bg-raised/40 focus:outline-2 focus:-outline-offset-2 focus:outline-brand', selection?.selected.has(rowKey(row)) && 'bg-nav-active/30')}
              >
                {selection && (
                  <td className="pl-4">
                    <input
                      type="checkbox"
                      aria-label={`Select ${selection.nameOf(rowKey(row))}`}
                      checked={selection.selected.has(rowKey(row))}
                      onChange={(e) => pick([rowKey(row)], e.target.checked)}
                      className="h-4 w-4 align-middle accent-brand"
                    />
                  </td>
                )}
                {columns.map((c) => (
                  <td key={c.key} data-open={c.opens || undefined} className={cx('px-3 xl:px-4', pad, c.className)}>
                    {c.render(row)}
                  </td>
                ))}
              </tr>
              </Fragment>
            ))
          : Array.from({ length: 12 }, (_, i) => (
              <tr key={i} className="border-b border-line/60">
                {columns.map((c) => (
                  <td key={c.key} className="px-3 py-3 xl:px-4">
                    <div className="h-3 w-3/4 animate-pulse rounded bg-raised" />
                  </td>
                ))}
              </tr>
            ))}
      </tbody>
    </table>
  )
}

/** The heading above a group's first row (and at the top of each page). */
function GroupRow({ group, above, span }: { group: RowGroup; above: RowGroup | undefined; span: number }) {
  if (group.key === above?.key) return null
  return (
    <tr className="border-b border-line/60 bg-raised/30">
      <th scope="colgroup" colSpan={span} className="px-4 py-2 text-left font-semibold">
        {group.name}
        {group.about && <span className="ml-3 font-normal text-muted">{group.about}</span>}
        {group.total !== null && <span className="ml-3 font-normal tabular-nums text-muted">{group.total.toLocaleString('en-US')}</span>}
      </th>
    </tr>
  )
}

function Cards<T>({ columns, rows, rowKey, label, groupOf, selection }: DataTableProps<T>) {
  if (!rows) return <div className="h-40 animate-pulse rounded-lg bg-raised" />
  const at = (phone: DataColumn<T>['phone'], row: T) => columns.filter((c) => c.phone === phone && !c.blank?.(row))
  return (
    <ul aria-label={label} className="cards space-y-3 text-sm">
      {rows.map((row, i) => {
        const key = rowKey(row)
        const picked = selection?.selected.has(key) ?? false
        const group = groupOf?.(row)
        const title = at('title', row)
        const small = at('small', row)
        const named = at(undefined, row)
        return (
          <li key={key}>
            {group && (i === 0 || groupOf?.(rows[i - 1]!).key !== group.key) && (
              <p className={cx('mb-2 px-1 font-semibold', i > 0 && 'pt-3')}>
                {group.name}
                {group.about && <span className="ml-2 font-normal text-muted">{group.about}</span>}
                {group.total !== null && <span className="ml-2 font-normal tabular-nums text-muted">{group.total.toLocaleString('en-US')}</span>}
              </p>
            )}
            <div data-row={key} className={cx('space-y-2 rounded-lg border bg-surface px-4 py-3', picked ? 'border-brand' : 'border-line')}>
              {title.length > 0 && (
                <div className="flex items-start gap-3">
                  {selection && <Tick selection={selection} row={key} />}
                  <div className="min-w-0 flex-1 break-words text-base">{title.map((c) => <Fragment key={c.key}>{c.render(row)}</Fragment>)}</div>
                  <div className="shrink-0 pt-0.5">{at('mark', row).map((c) => <Fragment key={c.key}>{c.render(row)}</Fragment>)}</div>
                </div>
              )}
              {at('line', row).map((c) => (
                <div key={c.key} className="min-w-0 break-words">
                  {c.render(row)}
                </div>
              ))}
              {named.length > 0 && (
                <div className="flex gap-3">
                  {selection && title.length === 0 && <Tick selection={selection} row={key} />}
                  <dl className="grid min-w-0 flex-1 grid-cols-[6rem_minmax(0,1fr)] items-baseline gap-x-3 gap-y-1.5">
                    {named.map((c) =>
                      c.header ? (
                        <div key={c.key} className="contents [&:has(dd:empty)]:hidden">
                          <dt className="text-muted">{c.header}</dt>
                          <dd className="min-w-0 break-words">{c.render(row)}</dd>
                        </div>
                      ) : (
                        <div key={c.key} className="col-span-2">
                          <dt className="sr-only">Actions</dt>
                          <dd>{c.render(row)}</dd>
                        </div>
                      ),
                    )}
                  </dl>
                </div>
              )}
              {small.length > 0 && (
                <dl className="flex flex-wrap items-center gap-x-4 gap-y-1 text-muted">
                  {small.map((c) => (
                    <div key={c.key} className="flex items-center gap-1.5">
                      <dt className="text-xs">{c.header}</dt>
                      <dd className="text-fg">{c.render(row)}</dd>
                    </div>
                  ))}
                </dl>
              )}
            </div>
          </li>
        )
      })}
    </ul>
  )
}

/** A card's box, with room around it for a thumb. */
function Tick({ selection, row }: { selection: Selection; row: number }) {
  const on = selection.selected.has(row)
  return (
    <label className="-my-3 -ml-4 py-3.5 pl-4 pr-1">
      <input
        type="checkbox"
        aria-label={`Select ${selection.nameOf(row)}`}
        checked={on}
        onChange={() => {
          const next = new Set(selection.selected)
          if (on) next.delete(row)
          else next.add(row)
          selection.onChange(next)
        }}
        className="block h-5 w-5 accent-brand"
      />
    </label>
  )
}

/** Among the filters on a phone; a wide list is sorted by its headings. */
export function ListSort<T>({ columns, sort, onSort }: { columns: SortableColumn<T>[]; sort: SortState | null; onSort: (sort: SortState | null) => void }) {
  if (!useNarrow()) return null
  return <PhoneSort columns={columns.filter((c) => c.sortable || c.value)} sort={sort} onSort={onSort} usual />
}

/** Picks which columns show. */
export function ColumnPicker<T>({ columns, hidden, onToggle }: { columns: DataColumn<T>[]; hidden: readonly string[]; onToggle: (key: string) => void }) {
  return (
    <Popover label="Columns" title="Columns to show">
      {() => <ColumnBoxes columns={columns} hidden={hidden} onToggle={onToggle} />}
    </Popover>
  )
}

/** The same boxes, for a panel that holds more. */
export function ColumnBoxes<T>({ columns, hidden, onToggle, wide }: { columns: DataColumn<T>[]; hidden: readonly string[]; onToggle: (key: string) => void; wide?: boolean }) {
  return (
    <div className={wide ? 'grid grid-cols-2 gap-2' : 'space-y-2'}>
      {columns.map((c) => (
        <Checkbox key={c.key} label={c.header} disabled={c.fixed} checked={c.fixed || !hidden.includes(c.key)} onChange={() => onToggle(c.key)} />
      ))}
    </div>
  )
}
