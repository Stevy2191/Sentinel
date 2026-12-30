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

/** An update that is under way, or the last one. */
export interface Progress {
  step: 'backing_up' | 'downloading' | 'restarting' | 'checking' | 'updated' | 'failed'
  /** Unix seconds. */
  at: number
  error: string | null
}

export const STEPS = [
  ['backing_up', 'Make a backup', 'This takes longest when there is much history.'],
  ['downloading', 'Download the new version', ''],
  ['restarting', 'Restart Sentinel', 'Usually under a minute. This page goes on by itself.'],
  ['checking', 'See whether it works', ''],
] as const

export const runs = (p: Progress | null | undefined) => p != null && p.step !== 'updated' && p.step !== 'failed'

export interface AboutSentinel {
  version: string
  /** Null when somebody built this Sentinel themselves. */
  build: Build | null
  uptime_seconds: number
  postgres: string
  timescale: string
  /** Null for people who may not manage settings. */
  updates:
    | (Found & {
        look: boolean
        /** False when the service that updates is not set up; null for people who may not. */
        button: boolean | null
        progress: Progress | null
      })
    | null
}

export const ABOUT = ['system', 'about']
export const useAbout = () =>
  useQuery({
    queryKey: ABOUT,
    queryFn: ({ signal }) => api<AboutSentinel>('GET', '/system/about', undefined, signal),
    // Sentinel is away for a moment in the middle: what was known stays.
    refetchInterval: (q) => (runs(q.state.data?.updates?.progress) ? 2_000 : 60_000),
  })

export const REPO = 'https://github.com/Stevy2191/Sentinel'

/** Adds the service that updates Sentinel. */
export const SET_UP = 'curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy/setup.sh && sudo sh setup.sh --updates on'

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
