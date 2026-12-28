import { useRef, useState } from 'react'
import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { ProfileCard } from '../profiles/ProfileCard'
import { ProfileEditor, type Editing } from '../profiles/ProfileEditor'
import { STARTER, copyOf, matchText, useProfiles } from '../profiles/profiles'
import { Button, STICKY_HEAD, cx, useToast } from '../ui'
import { Chip } from '../ui/Chip'

const MAX_BYTES = 64 * 1024

/** What Sentinel knows about kinds of devices, and people's own. */
export function DeviceProfiles() {
  const all = useProfiles()
  const toast = useToast()
  const mayChange = can(useMe(), 'settings.manage')
  const [params, setParams] = useSearchParams()
  const [editing, setEditing] = useState<Editing>()
  const file = useRef<HTMLInputElement>(null)
  const shown = all.data?.find((p) => p.id === params.get('profile')) ?? all.data?.[0]
  const open = (profile: string) => void setParams({ profile }, { flushSync: true })
  const read = async (chosen: File | undefined) => {
    if (!chosen) return
    if (chosen.size > MAX_BYTES) return void toast.push({ kind: 'error', title: 'The file is too large', detail: 'A profile has 64 KB at most.' })
    setEditing({ title: `Import ${chosen.name}`, source: await chosen.text(), hidden: false })
  }
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader
        title="Device profiles"
        actions={
          mayChange && (
            <>
              <Button onClick={() => file.current?.click()}>Import</Button>
              <input
                ref={file}
                type="file"
                hidden
                accept=".yaml,.yml"
                aria-label="Profile file"
                onChange={(e) => {
                  void read(e.target.files?.[0]).finally(() => {
                    // The same file can be chosen again after a change.
                    if (file.current) file.current.value = ''
                  })
                }}
              />
              <Button variant="primary" onClick={() => setEditing({ title: 'New profile', source: STARTER, hidden: false })}>
                + Profile
              </Button>
            </>
          )
        }
      />
      {all.isError && !all.data ? (
        <ErrorState error={all.error} what="the device profiles" onRetry={() => void all.refetch()} />
      ) : (
        <div className="grid min-h-0 flex-1 gap-5 lg:grid-cols-2">
          <div className="min-h-0 overflow-y-auto rounded-xl border border-line bg-surface">
            <table className="w-full text-sm" aria-label="Device profiles">
              <thead className={STICKY_HEAD}>
                <tr>
                  {['Profile', 'Given to', 'Hosts', 'From'].map((h) => (
                    <th key={h} className={cx('px-4 py-2.5 font-medium', h === 'Given to' && 'max-md:hidden')}>
                      {h}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {all.data?.map((p) => (
                  <tr key={`${p.id} ${p.own}`} className={cx('border-b border-line/60 align-top', p === shown && 'bg-raised')}>
                    <td className={cx('px-4 py-2.5', p === shown && 'font-semibold')}>
                      <button type="button" aria-current={p === shown || undefined} onClick={() => open(p.id)} className="text-left [overflow-wrap:anywhere] hover:underline">
                        {p.name}
                      </button>
                    </td>
                    <td className="px-4 py-2.5 text-muted max-md:hidden [overflow-wrap:anywhere]">
                      {p.matches[0] ? matchText(p.matches[0]) : '—'}
                      {p.matches.length > 1 && ` +${p.matches.length - 1}`}
                    </td>
                    <td className="px-4 py-2.5 tabular-nums">{p.hosts}</td>
                    <td className="whitespace-nowrap px-4 py-2.5">{p.problem ? <Chip kind="crit">✕ Not used</Chip> : p.hidden ? <Chip kind="plain">Hidden</Chip> : p.own ? <Chip kind="brand">Yours</Chip> : <span className="text-muted">Sentinel</span>}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {shown && (
            <ProfileCard
              key={`${shown.id} ${shown.own}`}
              profile={shown}
              onEdit={(source) => setEditing({ title: `Edit ${shown.name}`, source, hidden: shown.hidden, id: shown.id })}
              onCopy={(source) => setEditing({ title: `Copy ${shown.name}`, source: copyOf(source, all.data?.map((p) => p.id) ?? []), hidden: false })}
              onGone={() => setParams({}, { flushSync: true })}
            />
          )}
        </div>
      )}
      {editing && (
        <ProfileEditor
          start={editing}
          onClose={() => setEditing(undefined)}
          onSaved={(id) => {
            setEditing(undefined)
            open(id)
          }}
        />
      )}
    </div>
  )
}
