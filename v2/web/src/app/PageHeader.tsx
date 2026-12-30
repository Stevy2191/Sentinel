import type { ReactNode } from 'react'
import { PageJoke } from '../feedback/PageJoke'
import { usePageTitle } from './page-title'

export interface PageHeaderProps {
  title: string
  /** A count or one short line next to the title. */
  detail?: ReactNode
  /** Buttons on the right, main one last. */
  actions?: ReactNode
}

/** The top of every page: its name, and what you can do here. */
export function PageHeader({ title, detail, actions }: PageHeaderProps) {
  usePageTitle(title)
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
      <h1 className="text-2xl font-semibold">{title}</h1>
      {detail && <div className="text-sm text-muted">{detail}</div>}
      <PageJoke />
      {actions && <div className="ml-auto flex max-w-full flex-wrap items-center justify-end gap-2 max-md:has-[input[type=search]]:w-full">{actions}</div>}
    </div>
  )
}
