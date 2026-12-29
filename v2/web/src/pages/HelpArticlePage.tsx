import { useState, type ReactNode } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useLocation, useNavigate, useParams } from 'react-router'
import { api } from '../api/client'
import { useCrumb } from '../app/crumb'
import { usePageTitle } from '../app/page-title'
import { PAGES } from '../app/pages'
import { can, mayOpen, useMe } from '../auth/session'
import { Confirm } from '../feedback/Confirm'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { ArticleText } from '../help/ArticleText'
import { helpPath, useHelp } from '../help/data'
import { OWN_KEY } from '../help/own'
import { Time } from '../time/Time'
import { Button, buttonClass } from '../ui'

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
  const { data } = help
  const article = data?.bySlug.get(slug)
  const client = useQueryClient()
  const [deleting, setDeleting] = useState(false)
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/help/articles/${slug}`),
    onSuccess: async () => {
      await navigate('/help')
      await client.invalidateQueries({ queryKey: OWN_KEY })
    },
  })
  usePageTitle(article?.title ?? 'Help')
  useCrumb(article?.title)

  if (help.error) return <ErrorState error={help.error} what="Help" onRetry={() => void help.refetch()} />
  if (!data) return <Loading />
  if (!article) {
    return (
      <EmptyState title="No such article" joke="The author is probably still on lunch break." action={<Link to="/help" className="text-sm text-brand hover:underline">All articles</Link>}>
        It may have been renamed. Search for it in the Help wiki.
      </EmptyState>
    )
  }
  const headings = article.sections.filter((s) => s.id && s.level === 2)
  const related = article.links.map((l) => data.bySlug.get(l)).filter((a) => a !== undefined)
  const about = PAGES.filter((p) => p.help === slug && p.group && p.group !== 'Help' && mayOpen(me, p))

  return (
    <div className="flex flex-col gap-6 lg:flex-row lg:items-start">
      <article className="min-w-0 max-w-4xl flex-1 rounded-xl border border-line bg-surface p-5 lg:p-7">
        <p className="text-sm text-muted">
          {article.own ? (
            <>
              {article.group} · {article.minutes} min read · changed <Time at={article.own.updated_at} /> by {article.own.updated_by}
            </>
          ) : (
            <>
              {article.type === 'how-to' ? 'How-to' : 'Reference'} · {article.group} · {article.minutes} min read
            </>
          )}
        </p>
        <div className="mb-4 mt-2 flex flex-wrap items-start justify-between gap-3">
          <h1 className="min-w-0 break-words text-2xl font-semibold">{article.title}</h1>
          {article.own && can(me, 'settings.manage') && (
            <div className="flex gap-2">
              <Link to={`/help/${slug}/edit`} className={buttonClass('secondary')}>
                Edit
              </Link>
              <Button onClick={() => setDeleting(true)}>Delete</Button>
            </div>
          )}
        </div>
        <ArticleText article={article} section={decodeURIComponent(hash.slice(1))} onOpen={(to, id) => void navigate(helpPath(to, id))} />
        {deleting && (
          <Confirm title={`Delete “${article.title}”?`} action="Delete" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={() => setDeleting(false)}>
            Its text and pictures are gone for good.
          </Confirm>
        )}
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
