import { useMemo, useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { useSearchParams } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import type { Downtime } from '../downtime/downtime'
import { DowntimeDialog } from '../downtime/DowntimeDialog'
import { byDay, daysOf, isMonth, monthName, monthOf, shiftMonth, spanOf, type Calendar, type CalendarEntry, type DayEntry } from '../downtime/series'
import { SeriesDialog } from '../downtime/SeriesDialog'
import { ErrorState } from '../feedback/ErrorState'
import { useNarrow } from '../list/narrow'
import { LIVE } from '../live/live'
import { toZoned } from '../time/zoned'
import { useTimeZone } from '../time/useTimeZone'
import { Button, Modal, cx } from '../ui'

const WEEK = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']
/** Entries a day has room for. */
const ROOM = 3
const LOOKS: Record<CalendarEntry['state'], string> = {
  active: 'bg-brand/25 font-medium text-fg',
  upcoming: 'bg-raised text-fg',
  ended: 'text-muted',
  canceled: 'text-muted line-through',
}
const WORDS: Record<CalendarEntry['state'], string> = { active: 'goes on now', upcoming: 'planned', ended: 'over', canceled: 'canceled' }

const dayName = (day: string) => new Date(`${day}T00:00Z`).toLocaleDateString('en-US', { weekday: 'long', month: 'long', day: 'numeric', timeZone: 'UTC' })

/** Past and coming downtime, a month at a time. */
export function DowntimeCalendar() {
  const zone = useTimeZone()
  const narrow = useNarrow()
  const [params, setParams] = useSearchParams()
  const now = new Date()
  const today = toZoned(now.toISOString(), zone).slice(0, 10)
  const asked = params.get('month')
  const month = isMonth(asked) ? asked : monthOf(now, zone)
  const show = (m: string) => setParams({ month: m }, { flushSync: true })
  const days = useMemo(() => daysOf(month), [month])
  const span = new URLSearchParams(spanOf(days, zone)).toString()
  const calendar = useQuery({
    queryKey: ['downtimes', 'calendar', span],
    queryFn: ({ signal }) => api<Calendar>('GET', `/downtimes/calendar?${span}`, undefined, signal),
    placeholderData: keepPreviousData,
    meta: LIVE,
  })
  const entries = useMemo(() => byDay(calendar.data?.items ?? [], days, zone), [calendar.data, days, zone])
  const [opened, setOpened] = useState<CalendarEntry | null>(null)
  const [day, setDay] = useState<string | null>(null)
  const weeks = days.length / 7
  return (
    <div className="flex min-h-full flex-col gap-4 md:h-full">
      <PageHeader
        title={monthName(month)}
        actions={
          <>
            <Button onClick={() => show(monthOf(now, zone))}>Today</Button>
            <Button aria-label="Month before" onClick={() => show(shiftMonth(month, -1))}>
              ‹
            </Button>
            <Button aria-label="Month after" onClick={() => show(shiftMonth(month, 1))}>
              ›
            </Button>
          </>
        }
      />
      {calendar.isError && !calendar.data ? (
        <ErrorState what="the calendar" error={calendar.error} onRetry={() => void calendar.refetch()} />
      ) : narrow ? (
        <Agenda days={days.filter((d) => d.startsWith(month))} entries={entries} onOpen={setOpened} />
      ) : (
        <div role="table" aria-label="Downtime calendar" className={cx('flex flex-1 flex-col overflow-hidden rounded-xl border border-line bg-surface', weeks > 5 ? 'min-h-[38rem]' : 'min-h-[32rem]')}>
          <div role="row" className="grid grid-cols-7 border-b border-line text-sm text-muted">
            {WEEK.map((w) => (
              <div key={w} role="columnheader" className="px-2 py-2">
                {w}
              </div>
            ))}
          </div>
          {Array.from({ length: weeks }, (_, w) => (
            <div key={days[w * 7]} role="row" className="grid min-h-0 flex-1 grid-cols-7 border-line [&:not(:last-child)]:border-b">
              {days.slice(w * 7, w * 7 + 7).map((d) => {
                const all = entries.get(d) ?? []
                const some = all.length > ROOM ? all.slice(0, ROOM - 1) : all
                return (
                  <div key={d} role="cell" aria-label={dayName(d)} className={cx('min-w-0 space-y-0.5 overflow-hidden border-line p-1 [&:not(:last-child)]:border-r', !d.startsWith(month) && 'bg-bg/50')}>
                    <span className={cx('inline-block rounded-full px-1.5 text-xs tabular-nums leading-5', d === today ? 'bg-primary font-semibold text-on-primary' : 'text-muted')}>{Number(d.slice(8))}</span>
                    {some.map((e) => (
                      <Entry key={keyOf(e.entry)} of={e} onOpen={setOpened} />
                    ))}
                    {all.length > some.length && (
                      <button type="button" onClick={() => setDay(d)} className="block px-1.5 text-xs text-brand hover:underline">
                        {all.length - some.length} more
                      </button>
                    )}
                  </div>
                )
              })}
            </div>
          ))}
        </div>
      )}
      {calendar.data?.more && <p className="text-sm text-muted">There is more in this month than the calendar can show.</p>}
      {day && !opened && (
        <Modal open onClose={() => setDay(null)} title={dayName(day)} footer={<Button onClick={() => setDay(null)}>Close</Button>}>
          <ul className="space-y-1">
            {entries.get(day)?.map((e) => (
              <li key={keyOf(e.entry)}>
                <Entry of={e} onOpen={setOpened} />
              </li>
            ))}
          </ul>
        </Modal>
      )}
      {opened && <Opened entry={opened} onClose={() => setOpened(null)} />}
    </div>
  )
}

const keyOf = (e: CalendarEntry) => (e.id !== null ? `d${e.id}` : `s${e.series_id}/${e.series_day}`)

function Entry({ of: { entry: e, at }, onOpen }: { of: DayEntry; onOpen: (e: CalendarEntry) => void }) {
  const names = e.targets.map((t) => t.name).join(', ')
  return (
    <button type="button" onClick={() => onOpen(e)} title={`${e.reason} · ${names} · ${WORDS[e.state]}`} className={cx('block w-full truncate rounded px-1.5 text-left text-xs leading-5 hover:brightness-125', LOOKS[e.state])}>
      <span className="tabular-nums">{at ?? <span aria-label="goes on">↳</span>}</span> {e.reason}
      <span className="sr-only">, {WORDS[e.state]}</span>
    </button>
  )
}

function Agenda({ days, entries, onOpen }: { days: string[]; entries: Map<string, DayEntry[]>; onOpen: (e: CalendarEntry) => void }) {
  const busy = days.filter((d) => entries.get(d)?.length)
  if (busy.length === 0) return <p className="text-sm text-muted">No downtime this month.</p>
  return (
    <ul className="space-y-3">
      {busy.map((d) => (
        <li key={d}>
          <h2 className="mb-1 text-sm text-muted">{dayName(d)}</h2>
          {entries.get(d)?.map((e) => <Entry key={keyOf(e.entry)} of={e} onOpen={onOpen} />)}
        </li>
      ))}
    </ul>
  )
}

/** The downtime itself, or the series for a time that is not made yet. */
function Opened({ entry, onClose }: { entry: CalendarEntry; onClose: () => void }) {
  const one = useQuery({ queryKey: ['downtimes', entry.id], queryFn: ({ signal }) => api<Downtime>('GET', `/downtimes/${entry.id}`, undefined, signal), enabled: entry.id !== null, meta: LIVE })
  if (entry.id === null) return entry.series_id !== null && <SeriesDialog id={entry.series_id} onClose={onClose} />
  if (one.data) return <DowntimeDialog of={one.data} onClose={onClose} />
  return (
    one.isError && (
      <Modal open onClose={onClose} title={entry.reason} footer={<Button onClick={onClose}>Close</Button>}>
        <ErrorState what="the downtime" error={one.error} onRetry={() => void one.refetch()} />
      </Modal>
    )
  )
}
