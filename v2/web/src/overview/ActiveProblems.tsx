import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { OutsideVerdict } from '../outside/OutsideVerdict'
import { LIVE } from '../live/live'
import { ActionDialog } from '../problems/ActionDialog'
import { causes, fullTitle, WORST_FIRST, type Problem, type ProblemPage } from '../problems/problems'
import { SeverityBadge } from '../status/SeverityBadge'
import { Lasted } from '../time/Lasted'
import { Button, Card, ScrollBox, cx } from '../ui'
import { Chip } from '../ui/Chip'

const EDGE: Record<string, string> = { disaster: 'border-l-crit', high: 'border-l-crit', average: 'border-l-warn', warning: 'border-l-warn' }

/** Problems nobody has taken, the worst first. What another problem causes is
 * counted there; planned work is left out. */
export function ActiveProblems({ site }: { site: string }) {
  const mayAct = can(useMe(), 'problems.act')
  const [taking, setTaking] = useState<Problem | null>(null)
  const path = `/problems?acked=false&suppressed=false&symptoms=false&in_downtime=false&own_first=true&limit=50${site && `&folder_id=${site}`}`
  const query = useQuery({ queryKey: ['problems', 'active', path], queryFn: ({ signal }) => api<ProblemPage>('GET', path, undefined, signal), meta: LIVE })
  const page = query.data
  return (
    <Card
      title="Active problems"
      detail={
        page &&
        page.total > 0 && (
          <span className="flex flex-wrap items-baseline gap-2">
            {WORST_FIRST.map(({ value, label }) => {
              const n = page.severities[value]
              return n ? (
                <Chip key={value} kind={value === 'disaster' || value === 'high' ? 'crit' : value === 'information' ? 'plain' : 'warn'}>
                  {n.toLocaleString('en-US')} {label.toLowerCase()}
                </Chip>
              ) : null
            })}
            not acknowledged
          </span>
        )
      }
      actions={
        <Link to={`/problems${site && `?folder_id=${site}`}`} className="text-brand hover:underline">
          All problems
        </Link>
      }
    >
      {query.isError && !page ? (
        <p className="text-sm text-muted">Could not load them: {query.error.message}</p>
      ) : !page ? (
        <div className="h-32 animate-pulse rounded bg-raised" />
      ) : page.total === 0 ? (
        <p className="text-sm text-muted">None.</p>
      ) : (
        <>
          <ScrollBox label="Active problems">
            <ul className="border-t border-line/60 text-sm">
              {page.items.map((p) => (
                <li key={p.id} className={cx('flex items-center gap-3 max-md:flex-wrap border-b border-l-4 border-b-line/60 py-2.5 pl-3 pr-1', EDGE[p.severity] ?? 'border-l-line')}>
                  <div className="min-w-0 flex-1 max-md:basis-full">
                    <p className="flex flex-wrap items-center gap-x-3 gap-y-1">
                      <SeverityBadge severity={p.severity} />
                      <Link to={`/problems/${p.id}`} className="min-w-0 break-words font-semibold text-brand hover:underline">
                        {fullTitle(p, p.host.name)}
                      </Link>
                      {p.symptoms + p.hosts_cut_off > 0 && <Chip kind="brand">{causes(p)}</Chip>}
                      <OutsideVerdict host={p.host.id} />
                    </p>
                    {/* From the device: always plain text. */}
                    {p.output && <p className="mt-1 line-clamp-1 break-words max-md:line-clamp-2 text-muted">{p.output}</p>}
                  </div>
                  <span className="shrink-0 text-right text-muted max-md:flex-1 max-md:text-left">
                    {!site && p.site && `${p.site.name} · `}
                    <Lasted from={p.opened_at} />
                  </span>
                  {mayAct && (
                    <Button aria-label={`Acknowledge ${fullTitle(p, p.host.name)}`} onClick={() => setTaking(p)}>
                      Ack
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          </ScrollBox>
          {page.total > page.items.length && (
            <p className="mt-2 text-sm text-muted">
              The worst {page.items.length} of {page.total.toLocaleString('en-US')}
            </p>
          )}
        </>
      )}
      {taking && <ActionDialog action="acknowledge" ids={[taking.id]} problem={taking} name={fullTitle(taking, taking.host.name)} onClose={() => setTaking(null)} />}
    </Card>
  )
}
