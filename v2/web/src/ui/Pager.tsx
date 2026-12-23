import { Button } from './Button'
import { pageNumbers } from './page-numbers'

export interface PagerProps {
  /** What is paged, for screen readers. */
  label: string
  /** From 1. */
  page: number
  /** Rows on a page. */
  size: number
  /** Rows in all. */
  total: number
  onPage: (page: number) => void
}

/** Buttons for the pages of a list, and which rows these are. Nothing while
 * everything fits on one page. */
export function Pager({ label, page, size, total, onPage }: PagerProps) {
  const pages = Math.ceil(total / size)
  if (pages <= 1) return null
  return (
    <nav aria-label={label} className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 text-xs text-muted">
      <span className="tabular-nums">
        {(page - 1) * size + 1} to {Math.min(page * size, total)} of {total}
      </span>
      <div className="ml-auto flex flex-wrap items-center gap-1">
        <Button size="sm" disabled={page <= 1} onClick={() => onPage(page - 1)}>
          Previous
        </Button>
        {pageNumbers(page, pages).map((n, i) =>
          n === 0 ? (
            <span key={`gap-${i}`} className="px-1">
              …
            </span>
          ) : (
            <Button key={n} size="sm" variant={n === page ? 'primary' : undefined} aria-label={`Page ${n}`} aria-current={n === page ? 'page' : undefined} onClick={() => onPage(n)}>
              {n}
            </Button>
          ),
        )}
        <Button size="sm" disabled={page >= pages} onClick={() => onPage(page + 1)}>
          Next
        </Button>
      </div>
    </nav>
  )
}
