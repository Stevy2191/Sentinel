import { useEffect, useState } from 'react'
import { dayStyle, formatTime, relative, timeTitle, type TimeStyle } from './format'
import { useTimeZone } from './useTimeZone'

export interface TimeProps {
  /** ISO text from the API, or epoch seconds. */
  at: string | number
  /** `relative` shows "12 min ago" and the time on hover; `day` the time if
  * it is today, else the date. */
  style?: TimeStyle | 'relative' | 'day'
}

/** A moment in the user's time zone; hover shows UTC and how long ago. */
export function Time({ at, style = 'short' }: TimeProps) {
  const zone = useTimeZone()
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    if (style !== 'relative') return
    const t = setInterval(() => setNow(new Date()), 30_000)
    return () => clearInterval(t)
  }, [style])

  const date = new Date(typeof at === 'number' ? at * 1000 : at)
  if (Number.isNaN(date.getTime())) return <span>—</span>
  const local = formatTime(date, zone, 'full')
  return (
    <time
      dateTime={date.toISOString()}
      title={style === 'relative' || style === 'day' ? `${local} · ${formatTime(date, 'UTC', 'full')} UTC` : timeTitle(date, now)}
      onMouseEnter={() => setNow(new Date())}
      className="whitespace-nowrap tabular-nums"
    >
      {style === 'relative' ? relative(date, now) : formatTime(date, zone, style === 'day' ? dayStyle(date, now, zone) : style)}
    </time>
  )
}
