import { useId, type ReactNode } from 'react'
import { cx } from './cx'

export interface CardProps {
  title: string
  /** One short line beside the title. */
  detail?: ReactNode
  /** A link or small buttons at the right of the title. */
  actions?: ReactNode
  /** Less room around it, for a page with many. */
  tight?: boolean
  className?: string
  children: ReactNode
}

/** A titled box on a detail page. */
export function Card({ title, detail, actions, tight, className, children }: CardProps) {
  const id = useId()
  return (
    <section aria-labelledby={id} className={cx('min-w-0 rounded-xl border border-line bg-surface', tight ? 'px-4 py-3.5' : 'p-4 sm:p-5', className)}>
      <div className="mb-3 flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h2 id={id} className="font-semibold">
          {title}
        </h2>
        {detail && <p className="text-sm text-muted">{detail}</p>}
        {actions && <div className="ml-auto flex flex-wrap items-center justify-end gap-3 text-sm">{actions}</div>}
      </div>
      {children}
    </section>
  )
}
