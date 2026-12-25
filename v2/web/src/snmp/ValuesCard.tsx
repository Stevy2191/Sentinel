import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import type { Host } from '../host/host'
import { TryDialog } from '../profiles/TryDialog'
import type { ProfileDetail } from '../profiles/profiles'
import { Button, STICKY_HEAD } from '../ui'
import { CheckDialog } from './CheckDialog'
import { StartDialog } from './StartDialog'
import { alertText, isNumber, matches, nowText, openWords, plainName, readBy, type CustomCheck, type CustomProfile, type MibAnswer, type MibLook } from './checks'

interface ValuesCardProps {
  host: Host
  look: MibLook
  /** What its device is read with now. */
  profile: ProfileDetail | null
  /** In the filter at first. */
  find: string
}

/** What a device has of a MIB, to choose from. */
export function ValuesCard({ host, look, profile, find: first }: ValuesCardProps) {
  const [find, setFind] = useState(first)
  const [checks, setChecks] = useState(() => new Map(look.values.map((v) => [v.oid, v.check])))
  // Two checks of one value would only be in each other's way.
  const has = readBy(profile?.checks)
  const [picked, setPicked] = useState(() => new Set(look.values.filter((v) => v.useful).map((v) => v.oid)))
  const [drawn, setDrawn] = useState<ReadonlySet<string>>(new Set())
  const [editing, setEditing] = useState<MibAnswer>()
  const [starting, setStarting] = useState(false)
  const watched = new Set([...picked].filter((oid) => !has.has(oid)))
  const of = (v: MibAnswer) => checks.get(v.oid) ?? v.check
  const chosen: CustomCheck[] = look.values
    .filter((v) => watched.has(v.oid) || drawn.has(v.oid))
    .map((v) => ({ ...of(v), recommend: watched.has(v.oid) ? 'watch' : 'graph' }))
  const open = look.values.filter((v) => watched.has(v.oid) && openWords(of(v)).length > 0)
  const shown = look.values.filter((v) => matches(v, of(v), find))
  const tried = useMutation({ mutationFn: () => api<CustomProfile>('POST', '/snmp-checks/profile', { host_id: host.id, checks: chosen }) })
  const flip = (all: ReadonlySet<string>, oid: string) => {
    const next = new Set(all)
    if (!next.delete(oid)) next.add(oid)
    return next
  }
  const ready = chosen.length > 0 && open.length === 0
  return (
    <section aria-label={`Values of ${host.name}`} className="flex min-h-80 min-w-0 flex-col rounded-xl border border-line bg-surface">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 px-5 py-3.5 text-sm">
        <h2 className="text-base font-semibold">What {host.name} answers</h2>
        <p className="text-muted">{look.values.length} values, the useful ones first</p>
        <input type="search" aria-label="Filter" placeholder="Filter" value={find} onChange={(e) => setFind(e.target.value)} className="ml-auto h-9 w-56 max-w-full rounded-md border border-line bg-bg px-3" />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto border-y border-line">
        <table className="w-full text-sm" aria-label={`Values of ${host.name}`}>
          <thead className={STICKY_HEAD}>
            <tr>
              {['Monitor', 'Value', 'Now', 'Alert when', 'Graph'].map((h) => (
                <th key={h} className="px-4 py-2.5 font-medium">
                  {h}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {shown.map((v) => {
              const c = of(v)
              const name = plainName(c)
              const words = openWords(c)
              const number = isNumber(v, c)
              const on = watched.has(v.oid)
              const offered = has.has(v.oid)
              const fixed = offered || !!v.not_a_check
              return (
                <tr key={v.oid} className="border-b border-line/60 align-top last:border-0">
                  <td className="px-4 py-2.5">{!fixed && <input type="checkbox" aria-label={`Monitor ${name}`} checked={on} onChange={() => setPicked(flip(picked, v.oid))} className="h-4 w-4 accent-brand" />}</td>
                  <td className="px-4 py-2.5 [overflow-wrap:anywhere]" title={v.description}>
                    <span className="font-medium">{name}</span>
                    {v.table && <span className="text-muted"> ({v.rows === 1 ? '1 row' : `${v.rows} rows`})</span>}
                    <span className="block font-mono text-xs text-muted">{v.symbol}</span>
                  </td>
                  <td className="max-w-56 px-4 py-2.5 [overflow-wrap:anywhere]">{nowText(v, c)}</td>
                  <td className="px-4 py-2.5 [overflow-wrap:anywhere]">
                    {offered ? (
                      <span className="text-muted">
                        In the profile {profile?.name} already. <Link to={`/hosts/${host.id}`} className="text-brand hover:underline">Watch it on the host</Link>
                      </span>
                    ) : v.not_a_check ? (
                      <span className="text-muted">{v.not_a_check}</span>
                    ) : (
                      <button type="button" aria-label={`When to alert for ${name}`} onClick={() => setEditing(v)} className={`text-left hover:underline ${words.length && on ? 'text-warn' : 'text-brand'}`}>
                        {words.length > 0 ? `${on ? '▲ ' : ''}Say what ${words.length === 1 ? `“${words[0]}” means` : `${words.length} words mean`}` : (alertText(c) ?? (number ? 'Set a limit…' : 'Set…'))}
                      </button>
                    )}
                  </td>
                  <td className="px-4 py-2.5">
                    {number && !fixed ? <input type="checkbox" aria-label={`Graph ${name}`} checked={on || drawn.has(v.oid)} disabled={on} onChange={() => setDrawn(flip(drawn, v.oid))} className="h-4 w-4 accent-brand disabled:opacity-60" /> : <span className="text-muted">—</span>}
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
        {shown.length === 0 && <p className="py-10 text-center text-sm text-muted">{look.values.length === 0 ? look.message : 'Nothing fits the filter.'}</p>}
      </div>
      <div className="flex flex-wrap items-center gap-3 px-5 py-3.5 text-sm">
        <p className={open.length ? 'text-warn' : 'text-muted'}>
          {open.length > 0 ? `▲ ${open.length === 1 ? '1 value has' : `${open.length} values have`} words Sentinel does not know` : watched.size === 1 ? '1 value to monitor' : `${watched.size} values to monitor`}
          {look.more && '. Some tables were too long to read to the end.'}
        </p>
        <div className="ml-auto flex gap-2">
          <Button disabled={!ready} busy={tried.isPending} onClick={() => tried.mutate()}>
            Try on one device first
          </Button>
          <Button variant="primary" disabled={!ready} onClick={() => setStarting(true)}>
            Start monitoring
          </Button>
        </div>
        {tried.isError && (
          <div className="w-full">
            <FormError error={tried.error} />
          </div>
        )}
      </div>
      {editing && (
        <CheckDialog
          check={of(editing)}
          number={isNumber(editing, of(editing))}
          onClose={() => setEditing(undefined)}
          onSave={(c) => {
            setChecks(new Map(checks).set(editing.oid, c))
            setPicked(new Set(picked).add(editing.oid))
            setEditing(undefined)
          }}
        />
      )}
      {tried.data && <TryDialog profile={tried.data} start={host} onClose={() => tried.reset()} />}
      {starting && <StartDialog host={host} checks={chosen} onClose={() => setStarting(false)} />}
    </section>
  )
}
