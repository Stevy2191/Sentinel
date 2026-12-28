import { useEffect, useRef, type MouseEvent } from 'react'
import type { HelpArticle } from './types'

export interface ArticleTextProps {
  article: HelpArticle
  /** Heading to show first. */
  section?: string
  /** A link to another article (or a heading in this one) was clicked. */
  onOpen: (slug: string, section: string) => void
}

/** An article's body. The HTML comes from the build (v2/help, no raw HTML
 * allowed), or for your own articles from the server, which makes it safe. */
export function ArticleText({ article, section, onOpen }: ArticleTextProps) {
  const ref = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!section) return
    ref.current?.querySelector(`#${CSS.escape(section)}`)?.scrollIntoView({ block: 'start' })
  }, [article, section])

  const onClick = (e: MouseEvent) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
    const link = (e.target as Element).closest('a')
    const href = link?.getAttribute('href')
    if (!href?.startsWith('/help/')) return
    e.preventDefault()
    const [slug = '', id = ''] = href.slice('/help/'.length).split('#')
    onOpen(slug, id)
  }

  return <div ref={ref} onClick={onClick} className="help-text" dangerouslySetInnerHTML={{ __html: article.html }} />
}
