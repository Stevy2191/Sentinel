import type { ReactNode } from 'react'
import { useAgents } from '../agents/agents'
import { UpdateCard } from '../about/UpdateCard'
import { issueUrl, REPO, runs, short, useAbout, type AboutSentinel } from '../about/about'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { uptime } from '../system/health'
import { Time } from '../time/Time'
import { cx } from '../ui'

/** Which Sentinel this is, whether there is a newer one, and where it lives. */
export function About() {
  const about = useAbout()
  const a = about.data
  return (
    <div className="space-y-4">
      <PageHeader title="About" />
      {about.isError && !runs(a?.updates?.progress) && <ErrorState error={about.error} what="which Sentinel this is" onRetry={() => void about.refetch()} />}
      {about.isPending && <Loading />}
      {a && (
        <>
          <div className={cx('grid items-start gap-4', a.updates && 'xl:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]')}>
            <This about={a} />
            {a.updates && <UpdateCard about={a} updates={a.updates} away={about.isError} />}
          </div>
          <ul className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
            <Place href={issueUrl(a)} title="Report a problem">
              Opens a new issue on GitHub with your version filled in. Nothing else is sent.
            </Place>
            <Place href={REPO} title="Source code">
              Stevy2191/Sentinel on GitHub.
            </Place>
            <Place href={REPO} title="★ Leave a star">
              Like Sentinel? The button is at the top right of its page on GitHub.
            </Place>
            <Place href={`${REPO}/security/policy`} title="Report a security problem">
              Privately, so nobody can use it before it is fixed.
            </Place>
          </ul>
        </>
      )}
    </div>
  )
}

function This({ about: a }: { about: AboutSentinel }) {
  const agents = useAgents().data?.filter((x) => x.update !== null)
  const old = agents?.filter((x) => x.update !== 'current').length ?? 0
  return (
    <section aria-label="This Sentinel" className="rounded-xl border border-line bg-surface p-4 sm:p-5">
      <div className="flex items-center gap-4 border-b border-line/60 pb-4">
        <img src="/logo-large.webp" width={80} height={80} alt="" />
        <div>
          <p className="text-xl font-bold">Sentinel 2</p>
          <p className="text-sm text-muted">Self-hosted monitoring for networks, servers and services</p>
        </div>
      </div>
      <dl className="mt-3 grid grid-cols-[auto_minmax(0,1fr)] gap-x-6 gap-y-2.5 text-sm">
        <Row name="Installed">
          {a.build ? (
            <>
              Build of <Time at={a.build.at} /> <span className="font-mono text-xs text-muted">{short(a.build)}</span>
            </>
          ) : (
            `${a.version}, own build`
          )}
        </Row>
        <Row name="Running for">{uptime(a.uptime_seconds)}</Row>
        <Row name="Database">
          PostgreSQL {a.postgres}
          {a.timescale && `, TimescaleDB ${a.timescale}`}
        </Row>
        {agents && agents.length > 0 && <Row name="Agents">{old === 0 ? `${agents.length}, all up to date` : `${agents.length}, ${old} with an update`}</Row>}
        <Row name="License">AGPL-3.0, free and open source</Row>
      </dl>
    </section>
  )
}

function Row({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted">{name}</dt>
      <dd>{children}</dd>
    </>
  )
}

function Place({ href, title, children }: { href: string; title: string; children: ReactNode }) {
  return (
    <li className="rounded-xl border border-line p-4 text-sm">
      <a href={href} target="_blank" rel="noopener noreferrer" className="font-semibold text-brand hover:underline">
        {title} <span aria-hidden>↗</span>
      </a>
      <p className="mt-1 text-muted">{children}</p>
    </li>
  )
}
