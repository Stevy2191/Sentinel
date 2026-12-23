import { useQuery } from '@tanstack/react-query'
import type { HelpHit } from './search'
import type { HelpArticle } from './types'

export interface HelpData {
  articles: HelpArticle[]
  bySlug: Map<string, HelpArticle>
  search: (query: string, limit?: number) => HelpHit[]
}

/** The articles and their search index, loaded the first time they are
 * needed (they come with the app, so this works offline). */
export function useHelp() {
  return useQuery({
    queryKey: ['help'],
    queryFn: async (): Promise<HelpData> => {
      const [{ articles }, { createHelpSearch }] = await Promise.all([import('virtual:help'), import('./search')])
      return { articles, bySlug: new Map(articles.map((a) => [a.slug, a])), search: createHelpSearch(articles) }
    },
    staleTime: Infinity,
    gcTime: Infinity,
  })
}

export const helpPath = (slug: string, section = '') => `/help/${slug}${section && `#${section}`}`
