import { useEffect, useState } from 'react'
import { useNavigate } from 'react-router'
import { useKeys } from '../app/keys'
import { Logo } from '../app/Logo'
import { usePageTitle } from '../app/page-title'
import { LiveDot } from '../live/LiveDot'
import { OpenCounts } from '../problems/OpenCounts'
import { Board } from '../surveillance/Board'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { UpdateNotice } from '../update/UpdateNotice'

/** Surveillance on a wall: nothing around it, and larger on a larger
 * screen. */
export function Tv() {
  usePageTitle('Surveillance')
  const navigate = useNavigate()
  const leave = () => {
    if (document.fullscreenElement) void document.exitFullscreen()
    void navigate('/dashboards')
  }
  useKeys({ Escape: leave })
  // Every size follows the root's.
  useEffect(() => {
    const { style } = document.documentElement
    style.fontSize = 'clamp(16px, 1.05vw, 48px)'
    return () => {
      style.fontSize = ''
    }
  }, [])
  return (
    <main className="flex min-h-full flex-col gap-4 p-5 lg:h-full">
      <header className="flex flex-wrap items-center gap-x-5 gap-y-2">
        <Logo />
        <h1 className="flex-1 text-muted">Surveillance</h1>
        <UpdateNotice />
        <OpenCounts />
        <Clock />
        <LiveDot />
        <button type="button" onClick={leave} aria-label="Leave TV mode" title="Leave TV mode (Esc)" className="rounded-md px-2 py-1 text-muted hover:bg-raised hover:text-fg">
          <span aria-hidden>✕</span>
        </button>
      </header>
      <Board wall />
    </main>
  )
}

function Clock() {
  const zone = useTimeZone()
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 1_000)
    return () => clearInterval(t)
  }, [])
  return <time className="text-2xl font-bold tabular-nums">{formatTime(now, zone, 'clock')}</time>
}
