import { useEffect, useState } from 'react'
import { span } from '../host/triggers'

/** How long something took, or has been going on, kept up to date. */
export function Lasted({ from, to }: { from: string; to?: string | null }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (to) return
    const t = setInterval(() => setNow(Date.now()), 30_000)
    return () => clearInterval(t)
  }, [to])
  return <span className="whitespace-nowrap tabular-nums">{span(Math.max(0, (to ? Date.parse(to) : now) - Date.parse(from)) / 1000)}</span>
}
