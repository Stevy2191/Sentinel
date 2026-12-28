import type { HelpHit } from './search'
import { TypeBadge } from './TypeBadge'
import { helpPath } from './data'
import { Link } from 'react-router'

export interface HelpResultsProps {
  query: string
  hits: HelpHit[]
  /** Set in the side panel, where articles open in place. */
  onOpen?: (slug: string, section: string) => void
}

/** What a Help search found, best first. */
export function HelpResults({ query, hits, onOpen }: HelpResultsProps) {
  if (hits.length === 0) {
    return (
      <p className="text-sm text-muted">
        Nothing found for “{query}”. Try fewer or different words.
      </p>
    )
  }
  return (
    <ul className="space-y-4">
      {hits.map(({ article, section, excerpt }) => (
        <li key={article.slug}>
          <div className="flex flex-wrap items-center gap-2">
            <Link
              to={helpPath(article.slug, section.id)}
              onClick={(e) => {
                if (!onOpen || e.metaKey || e.ctrlKey || e.shiftKey) return
                e.preventDefault()
                onOpen(article.slug, section.id)
              }}
              className="font-medium text-brand hover:underline"
            >
              {article.title}
              {section.title && <span className="font-normal"> › {section.title}</span>}
            </Link>
            <TypeBadge type={article.type} />
          </div>
          <p className="mt-0.5 text-sm text-muted">{excerpt}</p>
        </li>
      ))}
    </ul>
  )
}
