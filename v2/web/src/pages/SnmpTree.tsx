import { useDeferredValue, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { AskCard } from '../snmp/AskCard'
import { EntryCard } from '../snmp/EntryCard'
import { TreeNode } from '../snmp/TreeNode'
import { above, useMibPlace, useMibs, type MibEntry } from '../snmp/mibs'
import { buttonClass, cx } from '../ui'

/** Where the standard values are: open from the start. */
const START = '1.3.6.1.2.1.1'

/** Everything that the MIB files name, as a tree. */
export function SnmpTree() {
  const me = useMe()
  const [params, setParams] = useSearchParams()
  const chosen = params.get('at') ?? START
  const [open, setOpen] = useState<ReadonlySet<string>>(() => new Set([...above(chosen), chosen]))
  const [text, setText] = useState('')
  const q = useDeferredValue(text.trim())
  const library = useMibs()
  const top = useMibPlace('')
  const here = useMibPlace(chosen)
  const hits = useQuery({
    enabled: q.length > 1,
    queryKey: ['mibs', 'search', q],
    queryFn: ({ signal }) => api<MibEntry[]>('GET', `/mibs/search?q=${encodeURIComponent(q)}`, undefined, signal),
    placeholderData: (last) => last,
  })
  const choose = (oid: string) => {
    setParams({ at: oid }, { replace: true, flushSync: true })
    // So the tree shows it once the search is empty again.
    setOpen(new Set([...open, ...above(oid), oid]))
  }
  const toggle = (oid: string) => {
    const next = new Set(open)
    if (!next.delete(oid)) next.add(oid)
    setOpen(next)
  }
  const own = library.data?.files.reduce((n, f) => n + f.modules.length, 0) ?? 0
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="SNMP tree"
        detail={library.data && `${library.data.shipped.length + own} modules, ${own} of them yours`}
        actions={
          can(me, 'settings.manage') && (
            <Link to="/config/snmp-checks" className={buttonClass('secondary')}>
              Add MIB files
            </Link>
          )
        }
      />
      {top.isError ? (
        <ErrorState error={top.error} what="the tree" onRetry={() => void top.refetch()} />
      ) : (
        <div className="grid min-h-0 flex-1 gap-5 lg:grid-cols-[26rem_minmax(0,1fr)]">
          <div className="flex min-h-0 flex-col gap-3 rounded-xl border border-line bg-surface p-4">
            <input type="search" aria-label="Search" placeholder="Name or number" value={text} onChange={(e) => setText(e.target.value)} className="h-9 w-full rounded-md border border-line bg-bg px-3 text-sm" />
            <div className="max-h-96 min-h-0 flex-1 overflow-y-auto font-mono text-xs lg:max-h-none">
              {q.length > 1 ? (
                <ul aria-label="Found">
                  {hits.data?.map((e) => (
                    <li key={`${e.oid} ${e.name}`}>
                      <button type="button" aria-pressed={e.oid === chosen} onClick={() => choose(e.oid)} className={cx('w-full rounded px-2 py-1 text-left [overflow-wrap:anywhere]', e.oid === chosen ? 'bg-nav-active' : 'hover:bg-raised')}>
                        {e.name} <span className="text-muted">{e.module}</span>
                      </button>
                    </li>
                  ))}
                  {hits.data?.length === 0 && <li className="px-2 py-1 text-muted">Nothing is called that.</li>}
                </ul>
              ) : (
                <ul role="tree" aria-label="SNMP tree">
                  {top.data?.below.map((e) => (
                    <TreeNode key={e.oid} entry={e} depth={0} open={open} chosen={chosen} onToggle={toggle} onChoose={choose} />
                  ))}
                </ul>
              )}
            </div>
          </div>
          <div className="flex min-h-0 min-w-0 flex-col gap-5">
            {here.isError ? <ErrorState error={here.error} what="this" onRetry={() => void here.refetch()} /> : here.data && <EntryCard entry={here.data.entry} />}
            {here.data && can(me, 'tools.use') && <AskCard key={here.data.entry.oid} entry={here.data.entry} />}
          </div>
        </div>
      )}
    </div>
  )
}
