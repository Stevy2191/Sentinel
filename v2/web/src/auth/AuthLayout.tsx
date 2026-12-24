import type { ReactNode } from 'react'
import { Logo } from '../app/Logo'
import { usePageTitle } from '../app/page-title'
import { cx } from '../ui'
import { CircuitBackground } from './CircuitBackground'

export interface AuthLayoutProps {
  /** Tab title, and the heading unless `heading` is given. */
  title: string
  /** Shown above the card's content; `null` hides it (screen readers still get the title). */
  heading?: string | null
  children: ReactNode
  footer?: ReactNode
  wide?: boolean
}

/** The frame of pages without the sidebar: signing in, setup, links from email. */
export function AuthLayout({ title, heading = title, children, footer, wide }: AuthLayoutProps) {
  usePageTitle(title)
  return (
    <div className="isolate h-full overflow-y-auto">
      <CircuitBackground />
      <main className={cx('mx-auto flex min-h-full flex-col justify-center gap-6 px-4 py-10', wide ? 'max-w-3xl' : 'max-w-sm')}>
        <div className="flex justify-center">
          <Logo size={128} alone />
        </div>
        <section className="rounded-xl border border-line bg-surface p-6">
          <h1 className={heading === null ? 'sr-only' : 'mb-4 text-balance break-words text-center text-lg font-semibold'}>{heading ?? title}</h1>
          {children}
        </section>
        {footer && <div className="text-center text-sm text-muted">{footer}</div>}
      </main>
    </div>
  )
}
