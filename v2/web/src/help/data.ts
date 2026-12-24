import { useMemo } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useOwnArticles } from './own'
import type { HelpHit } from './search'
import type { HelpArticle } from './types'

export interface HelpData {
  articles: HelpArticle[]
  bySlug: Map<string, HelpArticle>
  search: (query: string, limit?: number) => HelpHit[]
}

/** The articles and their search index, loaded the first time they are
 * needed (they come with the app, so this works offline). */
function useShipped() {
  return useQuery({
    queryKey: ['help', 'shipped'],
    queryFn: async () => {
      const [{ articles }, { createHelpSearch }] = await Promise.all([import('virtual:help'), import('./search')])
      return { articles, createHelpSearch }
    },
    staleTime: Infinity,
    gcTime: Infinity,
  })
}

/** The same with your own articles, first. While those cannot be loaded, the
 * others still show. */
export function useHelp() {
  const shipped = useShipped()
  const own = useOwnArticles()
  const data = useMemo((): HelpData | undefined => {
    if (!shipped.data || own.isPending) return undefined
    const articles = [...(own.data ?? []), ...shipped.data.articles]
    return { articles, bySlug: new Map(articles.map((a) => [a.slug, a])), search: shipped.data.createHelpSearch(articles) }
  }, [shipped.data, own.data, own.isPending])
  return { data, error: shipped.error, refetch: shipped.refetch }
}

export const helpPath = (slug: string, section = '') => `/help/${slug}${section && `#${section}`}`
