import type { ReactNode } from 'react'
import { cx, MENU_ITEM, Popover } from '../../ui'
import type { OverviewPage } from './boxes'

interface PageMenuProps {
  pages: OverviewPage[]
  /** The one that is open; null is Sentinel's. */
  open: OverviewPage | null
  onPick: (page: OverviewPage | null) => void
  onNew: () => void
}

/** Which Overview is shown: Sentinel's, their own or one that is shared. */
export function PageMenu({ pages, open, onPick, onNew }: PageMenuProps) {
  const item = (page: OverviewPage | null, close: () => void, name: ReactNode) => (
    <li key={page?.id ?? 0}>
      <button
        type="button"
        aria-current={page?.id === open?.id || undefined}
        onClick={() => {
          onPick(page)
          close()
        }}
        className={cx(MENU_ITEM, 'break-words', page?.id === open?.id && 'font-semibold text-brand')}
      >
        {name}
      </button>
    </li>
  )
  const mine = pages.filter((p) => p.mine)
  const others = pages.filter((p) => !p.mine)
  return (
    <Popover
      label={
        <span className="max-w-48 truncate">
          <span className="text-muted">Page:</span> {open?.name ?? 'Standard'}
        </span>
      }
      title="Overview pages"
    >
      {(close) => (
        <>
          <ul aria-label="Your pages">
            {item(null, close, 'Standard')}
            {mine.map((p) => item(p, close, p.name))}
          </ul>
          {others.length > 0 && (
            <div className="mt-2 border-t border-line pt-2">
              <h3 className="px-3 py-1 text-xs text-muted">Shared by others</h3>
              <ul>
                {others.map((p) =>
                  item(
                    p,
                    close,
                    <>
                      {p.name} <span className="font-normal text-muted">{p.owner}</span>
                    </>,
                  ),
                )}
              </ul>
            </div>
          )}
          <div className="mt-2 hidden border-t border-line pt-2 lg:block">
            <button
              type="button"
              onClick={() => {
                close()
                onNew()
              }}
              className={cx(MENU_ITEM, 'text-brand')}
            >
              New page
            </button>
          </div>
        </>
      )}
    </Popover>
  )
}
