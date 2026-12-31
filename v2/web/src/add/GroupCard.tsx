import { useState } from 'react'
import { whatText } from '../discovery/discovery'
import { ReviewDialog } from '../discovery/ReviewDialog'
import { STICKY_HEAD, cx } from '../ui'
import { checksOf, chosenOf, folderOf, groupChecks, kindOf, nameOf, targetOf, withSort, type Group, type Row } from './several'

interface GroupCardProps {
  group: Group
  /** The folder of those without a site. */
  usual: number
  folderName: (id: number) => string
  /** Names that two hosts would get. */
  taken: ReadonlySet<string>
  onChange: (key: number, next: (r: Row) => Row) => void
  onLeaveOut: (key: number) => void
}

/** Hosts that are alike, with one choice of checks for all of them. */
export function GroupCard({ group, usual, folderName, taken, onChange, onLeaveOut }: GroupCardProps) {
  const { rows } = group
  const problem = (r: Row) => r.refused ?? (taken.has(nameOf(r).trim().toLowerCase()) ? 'Another host in the list has this name.' : null)
  const wrong = rows.some(problem)
  const [open, setOpen] = useState(false)
  const [one, setOne] = useState<Row | null>(null)
  const shown = open || wrong
  const logins = [...new Set(rows.flatMap((r) => (r.seen?.credential ? [r.seen.credential.name] : [])))]
  return (
    <section aria-label={group.title} className="rounded-lg light-edge bg-surface p-5">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <span className="rounded bg-ok/15 px-2.5 py-0.5 text-xs font-medium tabular-nums text-ok">{rows.length}</span>
        <h2 className="font-semibold">{group.title}</h2>
        {logins.length > 0 && <span className="text-sm text-muted">{logins.join(', ')}</span>}
        <button type="button" aria-expanded={shown} className="ml-auto text-sm text-brand hover:underline disabled:hidden" disabled={wrong} onClick={() => setOpen(!open)}>
          {open ? 'Hide' : 'Show'} the {rows.length}
        </button>
      </div>
      <div className="mt-3 grid gap-x-4 gap-y-2 sm:grid-cols-2 xl:grid-cols-3">
        {groupChecks(rows).map((c) => (
          <label key={c.key} className="flex items-start gap-2.5 text-sm">
            <input
              type="checkbox"
              className="mt-0.5 h-4 w-4 accent-brand"
              checked={c.on === c.hosts}
              ref={(el) => {
                if (el) el.indeterminate = c.on > 0 && c.on < c.hosts
              }}
              onChange={(e) => {
                const on = e.target.checked
                for (const r of rows) onChange(r.key, (now) => withSort(now, c.key, on))
              }}
            />
            <span>
              {c.title}
              {c.hosts < rows.length && <span className="text-muted"> on {c.hosts}</span>}
            </span>
          </label>
        ))}
      </div>
      {shown && (
        <div className="mt-4 md:max-h-80 overflow-y-auto">
          <table className="w-full text-sm" aria-label={`Hosts: ${group.title}`}>
            <thead className={STICKY_HEAD}>
              <tr>
                <th className="py-2 pr-3 font-medium">Name</th>
                <th className="py-2 pr-3 font-medium">Address</th>
                <th className="py-2 pr-3 font-medium">What it is</th>
                <th className="py-2 pr-3 font-medium">Folder</th>
                <th className="py-2">
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.key} className="border-b border-line/60 align-top last:border-0">
                  <td className="py-1.5 pr-3">
                    <input aria-label={`Name of ${targetOf(r)}`} aria-invalid={!!problem(r) || !nameOf(r).trim()} className="h-9 w-full min-w-32 rounded-md border border-line bg-bg px-2.5 text-sm aria-[invalid=true]:border-crit" value={nameOf(r)} onChange={(e) => onChange(r.key, (now) => ({ ...now, refused: null, typed: { ...now.typed, name: e.target.value } }))} />
                    {problem(r) && <p className="mt-1 text-xs text-crit">{problem(r)}</p>}
                  </td>
                  <td className="py-3 pr-3 font-mono">{targetOf(r)}</td>
                  <td className="py-3 pr-3">{(r.seen && whatText(r.seen)) || <span className="text-muted">—</span>}</td>
                  <td className="py-3 pr-3">{folderName(folderOf(r, usual))}</td>
                  <td className={cx('whitespace-nowrap py-3 text-right')}>
                    <button type="button" aria-label={`Change ${nameOf(r)}`} className="mr-4 text-brand hover:underline" onClick={() => setOne(r)}>
                      Change
                    </button>
                    <button type="button" aria-label={`Leave out ${nameOf(r)}`} title="Leave out" className="text-muted hover:text-fg" onClick={() => onLeaveOut(r.key)}>
                      ✕
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {one && (
        <ReviewDialog
          title={targetOf(one)}
          facts={[
            ['It says it is', one.seen && whatText(one.seen)],
            ['Serial number', one.seen?.facts.serial ?? null],
            ['SNMP', one.seen?.snmp ?? null],
            ['Web page', one.seen?.web ?? null],
            ['Credential', one.seen?.credential?.name ?? null],
          ]}
          start={{ name: nameOf(one), kind: kindOf(one), folder: folderOf(one, usual), checks: chosenOf(one).map((c) => c.name) }}
          checks={checksOf(one)}
          action="Done"
          onSave={(v) => {
            onChange(one.key, (now) => ({ ...now, refused: null, typed: { name: v.name, kind: v.kind, folder: v.folder, without: checksOf(now).flatMap((c) => (v.checks.includes(c.name) ? [] : [c.name])) } }))
            setOne(null)
          }}
          onClose={() => setOne(null)}
        />
      )}
    </section>
  )
}
