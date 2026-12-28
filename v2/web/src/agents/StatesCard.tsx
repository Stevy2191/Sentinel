import { useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { SearchFilter, SelectFilter } from '../list/Filters'
import type { ServiceStatus } from '../status/types'
import { Card, STICKY_HEAD, ScrollBox, cx, sortRows, useNarrow, type SortState } from '../ui'
import { narrowed, stateChoices, worstOf, type SystemService } from './server'

/** How many are shown before someone asks for all. More than these can be
 * searched and filtered. */
const FEW = 10
const LOOKS = { failed: ['✕ ', 'text-crit'], stopped: ['✕ ', 'text-crit'], unhealthy: ['✕ ', 'text-crit'], restarting: ['▲ ', 'text-warn'], running: ['✓ ', 'text-ok'] } as Record<string, [string, string]>
/** Those in trouble first. */
const USUAL: SortState = { key: 'Now', dir: 'asc' }

export interface NumberColumn<T> {
  name: string
  value: (it: T) => number | null
  text: (value: number) => string
}

interface StatesCardProps<T> {
  title: string
  detail: string
  /** What one is called, over the names. */
  one: string
  found: T[]
  /** The check that watches one. */
  check: (name: string) => ServiceStatus | undefined
  more?: Array<NumberColumn<T>>
}

/** What runs on a server, with its state. */
export function StatesCard<T extends SystemService>({ title, detail, one, found, check, more = [] }: StatesCardProps<T>) {
  const narrow = useNarrow()
  const [all, setAll] = useState(false)
  const [words, setWords] = useState('')
  const [state, setState] = useState('')
  const [sort, setSort] = useState(USUAL)
  if (found.length === 0) return null

  const fits = narrowed(found, words, state)
  const number = more.find((c) => c.name === sort.key)
  const rows = sortRows(fits, number ? number.value : sort.key === one ? (s) => s.name : worstOf, sort.dir)
  const long = rows.length > FEW
  // The most used is what people look for, so a number starts with the highest.
  const by = (key: string, first: SortState['dir']) => setSort(sort.key === key ? { key, dir: sort.dir === 'asc' ? 'desc' : 'asc' } : { key, dir: first })
  const head = (key: string, first: SortState['dir'], look: string) => (
    <th scope="col" key={key} aria-sort={sort.key !== key ? undefined : sort.dir === 'asc' ? 'ascending' : 'descending'} className={cx('py-1.5 font-medium', look)}>
      <button type="button" onClick={() => by(key, first)} className="inline-flex items-center gap-1 hover:text-fg">
        {key}
        <span aria-hidden className={sort.key === key ? 'text-brand' : 'opacity-30'}>
          {(sort.key === key ? sort.dir : first) === 'desc' ? '▼' : '▲'}
        </span>
      </button>
    </th>
  )

  return (
    <Card
      title={title}
      detail={detail}
      actions={
        long && (
          <button type="button" aria-expanded={all} className="text-brand hover:underline" onClick={() => setAll(!all)}>
            {all ? 'Show fewer' : `Show all ${rows.length}`}
          </button>
        )
      }
    >
      {found.length > FEW && (
        <div className="mb-3 flex flex-wrap items-center gap-2" role="search" aria-label={title}>
          <SearchFilter value={words} onChange={setWords} placeholder={`Find a ${one.toLowerCase()}`} />
          <SelectFilter label="State" value={state} onChange={setState} options={stateChoices(found)} />
        </div>
      )}
      {rows.length === 0 ? (
        <p className="py-4 text-sm text-muted">Nothing fits. Clear the search or choose another state.</p>
      ) : (
        <Box label={title} scrolls={all && long && !narrow}>
          <table className="w-full text-sm" aria-label={title}>
            <thead className={STICKY_HEAD}>
              <tr>
                {head(one, 'asc', 'w-2/5 pr-4')}
                {head('Now', 'asc', '')}
                {more.map((c) => head(c.name, 'desc', 'pl-4 text-right'))}
              </tr>
            </thead>
            <tbody>
              {(all ? rows : rows.slice(0, FEW)).map((s) => {
                const watched = check(s.name)
                const [mark, color] = LOOKS[s.state] ?? ['', 'text-muted']
                return (
                  <tr key={s.name} className="border-b border-line/60 last:border-0">
                    <th scope="row" className="break-all py-2 pr-4 text-left font-mono text-xs font-normal">
                      {watched ? (
                        <Link to={`/services/${watched.id}`} className="text-brand hover:underline">
                          {s.name}
                        </Link>
                      ) : (
                        s.name
                      )}
                    </th>
                    <td className="py-2">
                      <span className={color}>
                        <span aria-hidden>{mark}</span>
                        {s.state.charAt(0).toUpperCase() + s.state.slice(1)}
                      </span>
                      {s.more && <span className="text-muted">, {s.more}</span>}
                    </td>
                    {more.map((c) => {
                      const n = c.value(s)
                      return (
                        <td key={c.name} className="whitespace-nowrap py-2 pl-4 text-right tabular-nums">
                          {n === null ? '—' : c.text(n)}
                        </td>
                      )
                    })}
                  </tr>
                )
              })}
            </tbody>
          </table>
        </Box>
      )}
    </Card>
  )
}

/** A long list scrolls inside its card; on a phone only the page scrolls. */
function Box({ label, scrolls, children }: { label: string; scrolls: boolean; children: ReactNode }) {
  return scrolls ? <ScrollBox label={label}>{children}</ScrollBox> : <div className="overflow-x-auto">{children}</div>
}
