import { Link, useMatches } from 'react-router'
import type { PageHandle } from './pages'
import { UserMenu } from './UserMenu'

/** On every page: where you are, help for this page, and your menu. */
export function TopBar({ onMenu }: { onMenu: () => void }) {
  const page = useMatches()
    .map((m) => (m.handle as PageHandle | undefined)?.page)
    .filter(Boolean)
    .pop()
  return (
    <header className="flex h-14 shrink-0 items-center gap-3 border-b border-line px-4 lg:px-7">
      <button type="button" onClick={onMenu} aria-label="Open the page list" className="h-9 w-9 rounded-md text-lg hover:bg-raised lg:hidden">
        <span aria-hidden>☰</span>
      </button>
      <nav aria-label="Where you are" className="min-w-0 flex-1 truncate text-sm text-muted">
        {page && (page.group ? `${page.group} / ${page.title}` : page.title)}
      </nav>
      <Link
        to={page ? `/help/${page.help}` : '/help'}
        aria-label="Help for this page"
        title="Help for this page"
        className="flex h-8 w-8 items-center justify-center rounded-full border border-line text-sm font-semibold hover:bg-raised"
      >
        ?
      </Link>
      <UserMenu />
    </header>
  )
}
