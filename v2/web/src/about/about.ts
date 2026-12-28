import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export interface Build {
  commit: string
  at: string
}

export interface Found {
  /** Null before the first look. */
  checked_at: string | null
  /** Why the last look failed. */
  error: string | null
  newer: { build: Build; changes: Array<{ title: string; commit: string }>; more: boolean } | null
}

export interface AboutSentinel {
  version: string
  /** Null when somebody built this Sentinel themselves. */
  build: Build | null
  uptime_seconds: number
  postgres: string
  timescale: string
  /** Null for people who may not manage settings. */
  updates: (Found & { look: boolean }) | null
}

export const ABOUT = ['system', 'about']
export const useAbout = () => useQuery({ queryKey: ABOUT, queryFn: ({ signal }) => api<AboutSentinel>('GET', '/system/about', undefined, signal), refetchInterval: 60_000 })

export const REPO = 'https://github.com/Stevy2191/Sentinel'

/** A commit as people write it. */
export const short = (build: Build) => build.commit.slice(0, 7)

/** What lies between two builds, on GitHub. */
export const changesUrl = (from: Build, to: Build) => `${REPO}/compare/${from.commit}...${to.commit}`

/** A new issue that says which Sentinel it is about, and nothing else. */
export function issueUrl(about: Pick<AboutSentinel, 'version' | 'build'>): string {
  const build = about.build ? `, build ${short(about.build)} of ${about.build.at.slice(0, 10)}` : ', own build'
  const body = `**What happened?**\n\n\n**What did you expect?**\n\n\n**How can we see it too?**\n\n\n---\nSentinel ${about.version}${build}\nThis page is public: leave out names, addresses and passwords.`
  return `${REPO}/issues/new?${new URLSearchParams({ body }).toString()}`
}
