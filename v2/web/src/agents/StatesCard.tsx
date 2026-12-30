import { useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { SearchFilter, SelectFilter } from '../list/Filters'
import { useHiddenColumns } from '../list/columns'
import type { ServiceStatus } from '../status/types'
import { Card, Checkbox, PhoneSort, Popover, STICKY_HEAD, ScrollBox, cx, sortRows, useNarrow, type SortState } from '../ui'
import { narrowed, stateChoices, worstOf, type SystemService } from './server'

/** How many are shown before someone asks for all. More than these can be
 * searched and filtered. */
const FEW = 10
const LOOKS = { failed: ['✕ ', 'text-crit'], stopped: ['✕ ', 'text-crit'], unhealthy: ['✕ ', 'text-crit'], restarting: ['▲ ', 'text-warn'], degraded: ['✕ ', 'text-crit'], rebuilding: ['▲ ', 'text-warn'], healthy: ['✓ ', 'text-ok'], running: ['✓ ', 'text-ok'] } as Record<string, [string, string]>
const NOW = 'State'
/** Those in trouble first. */
const USUAL: SortState = { key: NOW, dir: 'asc' }

export interface StateColumn<T> {
  name: string
  /** To sort by. Numbers start with the highest. */
  value: (it: T) => number | string | null
  render: (it: T) => ReactNode
  right?: boolean
  look?: string
  /** Not there until someone picks it. */
  off?: boolean
}

interface StatesCardProps<T> {
  title: string
  detail: string
  /** What one is called, over the names. */
  one: string
  found: T[]
  /** The check that watches one. */
  check: (name: string) => ServiceStatus | undefined
  more?: Array<StateColumn<T>>
  /** Over the list. */
  note?: ReactNode
}

/** What runs on a server, with its state. */
export function StatesCard<T extends SystemService>({ title, detail, one, found, check, more: every = [], note }: StatesCardProps<T>) {
  const narrow = useNarrow()
  const [all, setAll] = useState(false)
  const [words, setWords] = useState('')
  const [state, setState] = useState('')
  const [sort, setSort] = useState(USUAL)
  const { hidden, toggle } = useHiddenColumns(title, every.filter((c) => c.off).map((c) => c.name))
  if (found.length === 0) return null
  const more = every.filter((c) => !hidden.includes(c.name))

  const fits = narrowed(found, words, state)
  // Its column may be hidden since.
  const by = more.find((c) => c.name === sort.key)
  const rows = sortRows(fits, by ? by.value : sort.key === one ? (s) => s.name : worstOf, sort.dir)
  const long = rows.length > FEW
  // The most used is what people look for, so a number starts with the highest.
  const sortBy = (key: string, first: SortState['dir']) => setSort(sort.key === key ? { key, dir: sort.dir === 'asc' ? 'desc' : 'asc' } : { key, dir: first })
  const head = (key: string, first: SortState['dir'], look: string) => (
    <th scope="col" key={key} aria-sort={sort.key !== key ? undefined : sort.dir === 'asc' ? 'ascending' : 'descending'} className={cx('whitespace-nowrap py-1.5 font-medium', look)}>
      <button type="button" onClick={() => sortBy(key, first)} className="inline-flex items-center gap-1 hover:text-fg">
        {key}
        <span aria-hidden className={sort.key === key ? 'text-brand' : 'opacity-30'}>
          {(sort.key === key ? sort.dir : first) === 'desc' ? '▼' : '▲'}
        </span>
      </button>
    </th>
  )

  const columns = every.length > 1 && (
    <Popover label="Columns" title="Columns to show">
      {() => (
        <div className="space-y-2">
          {every.map((c) => (
            <Checkbox key={c.name} label={c.name} checked={!hidden.includes(c.name)} onChange={() => toggle(c.name)} />
          ))}
        </div>
      )}
    </Popover>
  )

  return (
    <Card
      title={title}
      detail={detail}
      actions={
        found.length <= FEW ? (
          columns
        ) : long && (
          <button type="button" aria-expanded={all} className="text-brand hover:underline" onClick={() => setAll(!all)}>
            {all ? 'Show fewer' : `Show all ${rows.length}`}
          </button>
        )
      }
    >
      {found.length > FEW && (
        <div className="mb-3 flex flex-wrap items-center gap-2">
          <div className="flex min-w-0 flex-wrap items-center gap-2" role="search" aria-label={title}>
            <SearchFilter value={words} onChange={setWords} placeholder={`Find a ${one.toLowerCase()}`} />
            <SelectFilter label="State" value={state} onChange={setState} options={stateChoices(found)} />
          </div>
          {columns && <div className="ml-auto">{columns}</div>}
        </div>
      )}
      {note}
      {rows.length === 0 ? (
        <p className="py-4 text-sm text-muted">Nothing fits. Clear the search or choose another state.</p>
      ) : (
        <>
          {narrow && rows.length > 2 && <PhoneSort columns={[one, NOW, ...more.map((c) => c.name)].map((name) => ({ key: name, header: name }))} sort={sort} onSort={(s) => setSort(s ?? USUAL)} />}
          <Box label={title} scrolls={all && long && !narrow}>
            <table className="stack flush w-full text-sm" aria-label={title}>
              <thead className={STICKY_HEAD}>
                <tr>
                  {head(one, 'asc', every.length ? 'pr-4' : 'w-2/5 pr-4')}
                  {head(NOW, 'asc', '')}
                  {more.map((c) => head(c.name, c.right ? 'desc' : 'asc', c.right ? 'pl-4 text-right' : 'pl-4'))}
                </tr>
              </thead>
              <tbody>
                {(all ? rows : rows.slice(0, FEW)).map((s) => {
                  const watched = check(s.name)
                  const [mark, color] = (!s.off && LOOKS[s.state]) || ['', 'text-muted']
                  return (
                    <tr key={s.name} className="border-b border-line/60 last:border-0">
                      <th scope="row" className={cx('break-words py-2 pr-4 text-left font-mono text-xs font-normal', s.off && 'text-muted')}>
                        {watched ? (
                          <Link to={`/services/${watched.id}`} className="text-brand hover:underline">
                            {s.name}
                          </Link>
                        ) : (
                          s.name
                        )}
                      </th>
                      <td className="py-2" data-h={NOW}>
                        <span className={cx('whitespace-nowrap', color)}>
                          <span aria-hidden>{mark}</span>
                          {s.state.charAt(0).toUpperCase() + s.state.slice(1)}
                        </span>
                        {s.more && <span className="text-muted">, {s.more}</span>}
                      </td>
                      {more.map((c) => (
                        <td key={c.name} data-h={c.name} className={cx('py-2 pl-4', c.right && 'whitespace-nowrap text-right tabular-nums', c.look)}>
                          {c.render(s)}
                        </td>
                      ))}
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </Box>
        </>
      )}
    </Card>
  )
}

/** A long list scrolls inside its card; on a phone only the page scrolls. */
function Box({ label, scrolls, children }: { label: string; scrolls: boolean; children: ReactNode }) {
  return scrolls ? <ScrollBox label={label}>{children}</ScrollBox> : <div className="overflow-x-auto">{children}</div>
}
