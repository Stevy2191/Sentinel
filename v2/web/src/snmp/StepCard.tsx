import type { ReactNode } from 'react'

/** One of the steps at the top of a page, in the order they are done. */
export function StepCard({ step, title, actions, children }: { step: number; title: string; actions?: ReactNode; children: ReactNode }) {
  return (
    <section aria-label={title} className="min-w-0 space-y-3 rounded-xl border border-line bg-surface p-5 text-sm">
      <div className="flex items-center gap-3">
        <span aria-hidden className="grid h-6 w-6 shrink-0 place-items-center rounded-full bg-brand/15 text-xs font-semibold text-brand">
          {step}
        </span>
        <h2 className="text-base font-semibold">{title}</h2>
        {actions && <div className="ml-auto">{actions}</div>}
      </div>
      {children}
    </section>
  )
}
