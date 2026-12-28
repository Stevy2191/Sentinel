import { useEffect, useRef, useState } from 'react'
import { Link } from 'react-router'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { ArticleText } from './ArticleText'
import { helpPath, useHelp } from './data'
import { HelpResults } from './HelpResults'

/**
 * The "?" panel: the current page's article beside the page, so you can
 * follow it while you work. Going to another page shows that page's article.
 */
export function HelpPanel({ article: pageArticle, onClose }: { article: string; onClose: () => void }) {
  const help = useHelp()
  const [query, setQuery] = useState('')
  const [shown, setShown] = useState({ page: pageArticle, slug: pageArticle, section: '' })
  if (shown.page !== pageArticle) setShown({ page: pageArticle, slug: pageArticle, section: '' })
  const body = useRef<HTMLDivElement>(null)
  const search = useRef<HTMLInputElement>(null)

  useEffect(() => search.current?.focus(), [])
  useEffect(() => {
    if (!shown.section) body.current?.scrollTo(0, 0)
  }, [shown])

  const open = (slug: string, section: string) => {
    setQuery('')
    setShown({ page: pageArticle, slug, section })
  }
  const article = help.data?.bySlug.get(shown.slug)

  return (
    <aside
      aria-label="Help"
      onKeyDown={(e) => e.key === 'Escape' && onClose()}
      className="fixed inset-0 z-30 flex flex-col border-line bg-surface sm:left-auto sm:w-96 sm:border-l xl:static xl:z-auto xl:shrink-0"
    >
      <div className="flex h-14 shrink-0 items-center gap-2 border-b border-line px-4">
        <input
          ref={search}
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="How do I…?"
          aria-label="Search help"
          className="h-9 min-w-0 flex-1 rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted"
        />
        <button type="button" onClick={onClose} aria-label="Close help" className="h-9 w-9 rounded-md text-lg text-muted hover:bg-raised hover:text-fg">
          <span aria-hidden>×</span>
        </button>
      </div>
      <div ref={body} className="min-h-0 flex-1 overflow-y-auto p-4">
        {help.error ? (
          <ErrorState error={help.error} what="Help" onRetry={() => void help.refetch()} />
        ) : !help.data ? (
          <Loading />
        ) : query.trim() ? (
          <HelpResults query={query} hits={help.data.search(query)} onOpen={open} />
        ) : article ? (
          <>
            {shown.slug !== pageArticle && (
              <button type="button" onClick={() => open(pageArticle, '')} className="mb-2 text-sm text-brand hover:underline">
                ← Help for this page
              </button>
            )}
            <h2 className="mb-3 text-lg font-semibold">{article.title}</h2>
            <ArticleText article={article} section={shown.section} onOpen={open} />
          </>
        ) : null}
      </div>
      <div className="flex shrink-0 justify-between border-t border-line px-4 py-2.5 text-sm">
        <Link to={helpPath(shown.slug)} onClick={onClose} className="text-brand hover:underline">
          Open as a page
        </Link>
        <Link to="/help" onClick={onClose} className="text-brand hover:underline">
          All articles
        </Link>
      </div>
    </aside>
  )
}
