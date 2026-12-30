import { Fragment, useState } from 'react'
import { folderPath, type Folder } from '../inventory/queries'
import { kindDef } from '../service/kinds'
import { Pager, Select, TextInput } from '../ui'
import { OutcomeChip } from './OutcomeChip'
import { narrow, OUTCOMES, reasonText, servicesText, upText, type HostPlan, type Outcome, type ServicePlan } from './plan'

const SIZE = 50

interface HostsTabProps {
  hosts: HostPlan[]
  folders: Folder[]
  without: string[]
  onWithout: (without: string[]) => void
}

/** Every host in the files, with its checks folded in. */
export function HostsTab({ hosts, folders, without, onWithout }: HostsTabProps) {
  const [words, setWords] = useState('')
  const [outcome, setOutcome] = useState<Outcome | ''>('')
  const [page, setPage] = useState(1)
  const [open, setOpen] = useState<string | null>(null)
  const found = narrow(hosts, words, outcome)
  const last = Math.max(1, Math.ceil(found.length / SIZE))
  const at = Math.min(page, last)
  const where = (id: number | null) => {
    const f = folders.find((x) => x.id === id)
    return f ? folderPath(f) : ''
  }
  return (
    <div>
      <div className="mb-3 grid gap-3 sm:grid-cols-[minmax(0,20rem)_12rem]">
        <TextInput label="Search" type="search" value={words} onChange={(e) => setWords(e.target.value)} />
        <Select
          label="Show"
          value={outcome}
          onChange={(e) => setOutcome(e.target.value as Outcome | '')}
          options={[{ value: '', label: 'All' }, ...(['new', 'existing', 'out'] as const).map((o) => ({ value: o, label: OUTCOMES[o] }))]}
        />
      </div>
      <div className="md:max-h-[36rem] overflow-auto rounded-lg border border-line" role="group" aria-label="List of hosts" tabIndex={0}>
        <table className="w-full text-sm" aria-label="Hosts">
          <thead className="sticky top-0 z-10 bg-surface text-left text-xs text-muted">
            <tr>
              <th className="px-3 py-2 font-medium">Import</th>
              <th className="px-3 py-2 font-medium">Host</th>
              <th className="px-3 py-2 font-medium max-md:hidden">Address</th>
              <th className="px-3 py-2 font-medium max-lg:hidden">Host check</th>
              <th className="px-3 py-2 font-medium max-lg:hidden">Folder</th>
              <th className="px-3 py-2 font-medium">Checks</th>
              <th className="px-3 py-2 font-medium" />
            </tr>
          </thead>
          <tbody>
            {found.slice((at - 1) * SIZE, at * SIZE).map((h) => {
              const shown = open === h.name
              return (
                <Fragment key={h.name}>
                  <tr className="border-t border-line/60 align-top">
                    <td className="px-3 py-2.5">
                      <input
                        type="checkbox"
                        aria-label={`Import ${h.name}`}
                        className="h-4 w-4 accent-brand"
                        checked={!without.includes(h.name)}
                        onChange={(e) => onWithout(e.target.checked ? without.filter((n) => n !== h.name) : [...without, h.name])}
                      />
                    </td>
                    <td className="break-words px-3 py-2">
                      <button type="button" aria-expanded={shown} onClick={() => setOpen(shown ? null : h.name)} className="text-left font-semibold hover:underline">
                        <span aria-hidden className="mr-1.5 inline-block w-3 text-muted">
                          {shown ? '▾' : '▸'}
                        </span>
                        {h.name}
                      </button>
                      {h.notes.map((n) => (
                        <p key={n} className="ml-[1.125rem] text-xs text-muted">
                          {n}
                        </p>
                      ))}
                    </td>
                    <td className="break-all px-3 py-2 max-md:hidden">{h.address}</td>
                    <td className="px-3 py-2 max-lg:hidden">{upText(h)}</td>
                    <td className="px-3 py-2 max-lg:hidden">{where(h.folder_id)}</td>
                    <td className="px-3 py-2">{servicesText(h.services)}</td>
                    <td className="px-3 py-2 text-right">
                      <OutcomeChip outcome={h.outcome} />
                    </td>
                  </tr>
                  {shown && (
                    <tr>
                      <td />
                      <td colSpan={6} className="px-3 pb-4">
                        <HostChecks host={h} />
                      </td>
                    </tr>
                  )}
                </Fragment>
              )
            })}
          </tbody>
        </table>
        {found.length === 0 && <p className="px-6 py-10 text-center text-sm text-muted">No host matches.</p>}
      </div>
      <Pager label="Pages of hosts" page={at} size={SIZE} total={found.length} onPage={setPage} />
    </div>
  )
}

function HostChecks({ host }: { host: HostPlan }) {
  return (
    <div className="space-y-2 pl-[1.125rem]">
      {host.parents.length > 0 && (
        <p>
          <span className="text-muted">Reached through</span> {host.parents.join(', ')}
        </p>
      )}
      {host.alerts_off && <p>Its alerts stay off, as in Nagios.</p>}
      {host.services.length === 0 ? (
        <p className="text-muted">No checks of its own.</p>
      ) : (
        <table className="w-full" aria-label={`Checks of ${host.name}`}>
          <tbody>
            {host.services.map((s) => (
              <tr key={s.name} className="border-b border-line/60 align-top last:border-0">
                <td className="break-words py-1.5 pr-3">{s.name}</td>
                <td className="px-3 py-1.5 text-muted">{s.kind ? kindDef(s.kind)?.name : ''}</td>
                <td className="px-3 py-1.5 text-muted">{about(s)}</td>
                <td className="py-1.5 pl-3 text-right">
                  <OutcomeChip outcome={s.outcome} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  )
}

const about = (s: ServicePlan) => [...(s.waits_for ? [reasonText({ waits_for: s.waits_for, text: '' })] : []), ...s.notes, ...(s.depends_on.length > 0 ? [`Depends on ${s.depends_on.join(', ')}`] : [])].join(' ')
