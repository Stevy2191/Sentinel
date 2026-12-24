import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { HelpArticle, HelpSection } from './types'

/** The group your own articles are in. */
export const OWN_GROUP = 'Your own'

interface OwnArticle {
  slug: string
  title: string
  html: string
  sections: HelpSection[]
  links: string[]
  updated_at: string
  updated_by: string
}

const SUMMARY = 160

/** One of your own articles, in the shape of those that come with Sentinel. */
export function ownArticle({ updated_at, updated_by, ...a }: OwnArticle): HelpArticle {
  const text = a.sections.map((s) => s.text).join(' ')
  const start = a.sections.find((s) => s.text)?.text ?? ''
  return {
    ...a,
    group: OWN_GROUP,
    type: 'how-to',
    summary: start.length > SUMMARY ? `${start.slice(0, start.lastIndexOf(' ', SUMMARY))}…` : start,
    minutes: Math.max(1, Math.round(text.split(/\s+/).length / 200)),
    own: { updated_at, updated_by },
  }
}

export const OWN_KEY = ['help', 'own']

/** Your own articles, by title. */
export function useOwnArticles() {
  return useQuery({
    queryKey: OWN_KEY,
    queryFn: async ({ signal }) => (await api<OwnArticle[]>('GET', '/help/articles', undefined, signal)).map(ownArticle),
    staleTime: 60_000,
  })
}

/** Where a problem or service says what to do. */
export interface ServiceRunbook {
  runbook: { slug: string; title: string } | null
  /** The service's own, not the one its host has. */
  own: boolean
}
