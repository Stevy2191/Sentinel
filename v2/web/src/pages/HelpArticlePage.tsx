import type { ReactNode } from 'react'
import { Link, useLocation, useNavigate, useParams } from 'react-router'
import { useCrumb } from '../app/crumb'
import { usePageTitle } from '../app/page-title'
import { PAGES } from '../app/pages'
import { can, useMe } from '../auth/session'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { ArticleText } from '../help/ArticleText'
import { helpPath, useHelp } from '../help/data'

function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="rounded-xl border border-line bg-surface p-5 text-sm">
      <h2 className="mb-3 text-base font-semibold">{title}</h2>
      {children}
    </section>
  )
}

/** One Help article, with its headings, related articles and the pages it is about. */
export function HelpArticlePage() {
  const { article: slug = '' } = useParams()
  const { hash } = useLocation()
  const navigate = useNavigate()
  const me = useMe()
  const help = useHelp()
  const article = help.data?.bySlug.get(slug)
  usePageTitle(article?.title ?? 'Help')
  useCrumb(article?.title)

  if (help.error) return <ErrorState error={help.error} what="Help" onRetry={() => void help.refetch()} />
  if (!help.data) return <Loading />
  if (!article) {
    return (
      <EmptyState title="No such article" action={<Link to="/help" className="text-sm text-brand hover:underline">All articles</Link>}>
        It may have been renamed. Search for it in the Help wiki.
      </EmptyState>
    )
  }
  const headings = article.sections.filter((s) => s.id && s.level === 2)
  const related = article.links.map((l) => help.data.bySlug.get(l)).filter((a) => a !== undefined)
  const about = PAGES.filter((p) => p.help === slug && p.group && p.group !== 'Help' && (!p.permission || can(me, p.permission)))

  return (
    <div className="flex flex-col gap-6 lg:flex-row lg:items-start">
      <article className="min-w-0 max-w-4xl flex-1 rounded-xl border border-line bg-surface p-5 lg:p-7">
        <p className="text-sm text-muted">
          {article.type === 'how-to' ? 'How-to' : 'Reference'} · {article.group} · {article.minutes} min read
        </p>
        <h1 className="mb-4 mt-2 text-2xl font-semibold">{article.title}</h1>
        <ArticleText article={article} section={decodeURIComponent(hash.slice(1))} onOpen={(to, id) => void navigate(helpPath(to, id))} />
      </article>
      <div className="grid gap-5 sm:grid-cols-3 lg:sticky lg:top-0 lg:w-64 lg:shrink-0 lg:grid-cols-1">
        {headings.length > 1 && (
          <Card title="On this page">
            <ul className="space-y-2">
              {headings.map((h) => (
                <li key={h.id}>
                  <Link to={helpPath(slug, h.id)} className="text-brand hover:underline">
                    {h.title}
                  </Link>
                </li>
              ))}
            </ul>
          </Card>
        )}
        {related.length > 0 && (
          <Card title="Related">
            <ul className="space-y-2">
              {related.map((a) => (
                <li key={a.slug}>
                  <Link to={helpPath(a.slug)} className="text-brand hover:underline">
                    {a.title}
                  </Link>
                </li>
              ))}
            </ul>
          </Card>
        )}
        {about.length > 0 && (
          <Card title="Go there">
            <div className="flex flex-wrap gap-2">
              {about.map((p) => (
                <Link key={p.path} to={p.path} className="rounded-md bg-primary px-3 py-1.5 font-medium text-on-primary hover:bg-primary/90">
                  {p.title}
                </Link>
              ))}
            </div>
          </Card>
        )}
      </div>
    </div>
  )
}
