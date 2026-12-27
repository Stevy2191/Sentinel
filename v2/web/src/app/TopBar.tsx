import { Link } from 'react-router'
import { LiveDot } from '../live/LiveDot'
import { BackButton } from './BackButton'
import type { Crumb } from './crumb'
import { pageAt, useCurrentPage } from './current-page'
import { groupOf } from './pages'
import { PendingChanges } from '../pending/PendingChanges'
import { OpenCounts } from '../problems/OpenCounts'
import { GlobalSearch } from '../search/GlobalSearch'
import { UpdateNotice } from '../update/UpdateNotice'
import { UserMenu } from './UserMenu'

export interface TopBarProps {
  /** What a detail page shows, such as a host's name. */
  crumb: Crumb | null
  helpOpen: boolean
  onMenu: () => void
  onHelp: () => void
}

/** On every page: where you are, help for this page, and your menu. */
export function TopBar({ crumb, helpOpen, onMenu, onHelp }: TopBarProps) {
  const page = useCurrentPage()
  const parent = pageAt(crumb?.under ?? page?.parent)
  const group = groupOf(parent ?? page)
  return (
    <header className="flex h-14 shrink-0 items-center gap-3 border-b border-line px-4 lg:px-7">
      <button type="button" onClick={onMenu} aria-label="Open the page list" className="h-9 w-9 rounded-md text-lg hover:bg-raised lg:hidden">
        <span aria-hidden>☰</span>
      </button>
      <BackButton menu={page?.group !== undefined} up={crumb?.parent?.to ?? parent?.path} />
      <nav aria-label="Where you are" className="min-w-0 flex-1 truncate text-sm text-muted">
        {group && `${group} / `}
        {parent && (
          <>
            <Link to={parent.path} className="hover:text-fg hover:underline">
              {parent.title}
            </Link>
            {' / '}
          </>
        )}
        {crumb?.parent && (
          <>
            <Link to={crumb.parent.to} className="hover:text-fg hover:underline">
              {crumb.parent.label}
            </Link>
            {' / '}
          </>
        )}
        {crumb?.label ?? page?.title}
      </nav>
      <UpdateNotice />
      <GlobalSearch />
      <PendingChanges />
      <OpenCounts />
      <LiveDot />
      <button
        type="button"
        onClick={onHelp}
        aria-label="Help for this page"
        aria-expanded={helpOpen}
        title="Help for this page"
        className="flex h-8 w-8 items-center justify-center rounded-full border border-line text-sm font-semibold hover:bg-raised"
      >
        ?
      </button>
      <UserMenu />
    </header>
  )
}
