import { useDeferredValue } from 'react'
import { Link, useSearchParams } from 'react-router'
import { usePageTitle } from '../app/page-title'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { helpPath, HIDDEN_GROUP, useHelp } from '../help/data'
import { OWN_GROUP } from '../help/own'
import { HelpResults } from '../help/HelpResults'

const DEV_DOCS = 'https://github.com/Stevy2191/Sentinel/tree/main/v2/docs/dev'

/** The Help wiki's front page: search first, then every article by group. */
export function HelpHome() {
  usePageTitle('Help wiki')
  const me = useMe()
  const help = useHelp()
  const [params, setParams] = useSearchParams()
  const query = params.get('q') ?? ''
  const asked = useDeferredValue(query.trim())

  if (help.error) return <ErrorState error={help.error} what="Help" onRetry={() => void help.refetch()} />
  if (!help.data) return <Loading />
  const { search } = help.data
  const articles = help.data.articles.filter((a) => a.group !== HIDDEN_GROUP)
  const mayWrite = can(me, 'settings.manage')
  const groups = [...new Set([...(mayWrite ? [OWN_GROUP] : []), ...articles.map((a) => a.group)])]

  return (
    <>
      <div className="mx-auto max-w-2xl pb-8 pt-6 text-center">
        <h1 className="text-3xl font-semibold">How do I…?</h1>
        <input
          type="search"
          autoFocus
          value={query}
          onChange={(e) => setParams(e.target.value ? { q: e.target.value } : {}, { replace: true })}
          aria-label="Search help"
          placeholder="pause a host"
          className="mt-5 h-11 w-full rounded-lg border border-line bg-surface px-4 placeholder:text-muted"
        />
        <p className="mt-3 text-sm text-muted">
          Searches every article, typos forgiven. The <strong className="text-fg">?</strong> in the top bar opens the article for the page you are on.
        </p>
      </div>
      {asked && (
        <section aria-label="Search results" className="mb-6 rounded-xl border border-line bg-surface p-5">
          <h2 className="mb-4 font-semibold">Results for “{asked}”</h2>
          <HelpResults query={asked} hits={search(asked)} />
        </section>
      )}
      <div className="grid gap-5 sm:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-5">
        {groups.map((g) => (
          <section key={g} aria-label={g} className="rounded-xl border border-line bg-surface p-5">
            <div className="mb-3 flex items-baseline justify-between gap-3">
              <h2 className="font-semibold">{g}</h2>
              {g === OWN_GROUP && mayWrite && (
                <Link to="/help/new" className="text-sm text-brand hover:underline">
                  Write one
                </Link>
              )}
            </div>
            <ul className="md:max-h-96 space-y-2 overflow-y-auto text-sm">
              {articles
                .filter((a) => a.group === g)
                .map((a) => (
                  <li key={a.slug}>
                    <Link to={helpPath(a.slug)} className="text-brand hover:underline">
                      {a.title}
                    </Link>
                  </li>
                ))}
            </ul>
          </section>
        ))}
      </div>
      <div className="mt-5 flex justify-between text-sm text-muted">
        <span>{articles.filter((a) => !a.own).length} articles, updated with each release</span>
        <a href={DEV_DOCS} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
          Developer docs
        </a>
      </div>
    </>
  )
}
