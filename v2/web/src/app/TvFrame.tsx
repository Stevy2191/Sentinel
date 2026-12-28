import { useEffect, useState, type ReactNode } from 'react'
import { useNavigate } from 'react-router'
import { LiveDot } from '../live/LiveDot'
import { OpenCounts } from '../problems/OpenCounts'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { UpdateNotice } from '../update/UpdateNotice'
import { useKeys } from './keys'
import { Logo } from './Logo'
import { usePageTitle } from './page-title'

interface TvFrameProps {
  title: string
  /** The page to go back to. */
  back: string
  children: ReactNode
}

/** A page on a wall: nothing around it, and larger on a larger screen. */
export function TvFrame({ title, back, children }: TvFrameProps) {
  usePageTitle(title)
  const navigate = useNavigate()
  const leave = () => {
    if (document.fullscreenElement) void document.exitFullscreen()
    void navigate(back)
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
        <h1 className="min-w-0 flex-1 truncate text-muted">{title}</h1>
        <UpdateNotice />
        <OpenCounts />
        <Clock />
        <LiveDot />
        <button type="button" onClick={leave} aria-label="Leave TV mode" title="Leave TV mode (Esc)" className="rounded-md px-2 py-1 text-muted hover:bg-raised hover:text-fg">
          <span aria-hidden>✕</span>
        </button>
      </header>
      {children}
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
