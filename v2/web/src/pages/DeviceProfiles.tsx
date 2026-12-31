import { useRef, useState } from 'react'
import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { withParam } from '../list/address'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { ProfileCard } from '../profiles/ProfileCard'
import { ProfileEditor, type Editing } from '../profiles/ProfileEditor'
import { STARTER, copyOf, matchText, useProfiles, type DeviceProfile } from '../profiles/profiles'
import { Button, cx, useToast, type Column } from '../ui'
import { Chip } from '../ui/Chip'

const MAX_BYTES = 64 * 1024

const from = (p: DeviceProfile) => (p.problem ? { key: 'unused', name: 'Not used' } : p.hidden ? { key: 'hidden', name: 'Hidden' } : p.own ? { key: 'own', name: 'Yours' } : { key: 'sentinel', name: 'Sentinel' })
const FACETS: Facet<DeviceProfile>[] = [
  { key: 'from', label: 'From', of: from },
  { key: 'used', label: 'Hosts', of: (p) => (p.hosts > 0 ? { key: 'yes', name: 'With hosts' } : { key: 'no', name: 'Without' }) },
]
const SEARCH = (p: DeviceProfile) => [p.name, p.id, p.about, ...p.matches.map(matchText)]

/** What Sentinel knows about kinds of devices, and people's own. */
export function DeviceProfiles() {
  const all = useProfiles()
  const toast = useToast()
  const mayChange = can(useMe(), 'settings.manage')
  const [params, setParams] = useSearchParams()
  const [editing, setEditing] = useState<Editing>()
  const file = useRef<HTMLInputElement>(null)
  const shown = all.data?.find((p) => p.id === params.get('profile')) ?? all.data?.[0]
  const open = (profile: string) => void setParams(withParam('profile', profile), { flushSync: true })
  const columns: Column<DeviceProfile>[] = [
    {
      key: 'name',
      header: 'Profile',
      sortValue: (p) => p.name,
      render: (p) => (
        <button type="button" aria-current={p === shown || undefined} onClick={() => open(p.id)} className={cx('text-left [overflow-wrap:anywhere] hover:underline', p === shown && 'font-semibold')}>
          {p.name}
        </button>
      ),
    },
    {
      key: 'given',
      header: 'Given to',
      render: (p) => (
        <span className="text-muted [overflow-wrap:anywhere]">
          {p.matches[0] ? matchText(p.matches[0]) : '—'}
          {p.matches.length > 1 && ` +${p.matches.length - 1}`}
        </span>
      ),
    },
    { key: 'hosts', header: 'Hosts', phone: 'small', sortValue: (p) => p.hosts, render: (p) => <span className="tabular-nums">{p.hosts}</span> },
    {
      key: 'from',
      header: 'From',
      phone: 'mark',
      sortValue: (p) => from(p).name,
      render: (p) => <span className="whitespace-nowrap">{p.problem ? <Chip kind="crit">✕ Not used</Chip> : p.hidden ? <Chip kind="plain">Hidden</Chip> : p.own ? <Chip kind="brand">Yours</Chip> : <span className="text-muted">Sentinel</span>}</span>,
    },
  ]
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
          <SiftedTable label="Device profiles" columns={columns} rows={all.data ?? []} rowKey={(p) => `${p.id} ${p.own}`} current={shown && `${shown.id} ${shown.own}`} facets={FACETS} search={SEARCH} placeholder="Profile" loading={all.isPending} />
          {shown && (
            <ProfileCard
              key={`${shown.id} ${shown.own}`}
              profile={shown}
              onEdit={(source) => setEditing({ title: `Edit ${shown.name}`, source, hidden: shown.hidden, id: shown.id })}
              onCopy={(source) => setEditing({ title: `Copy ${shown.name}`, source: copyOf(source, all.data?.map((p) => p.id) ?? []), hidden: false })}
              onGone={() => setParams(withParam('profile', null), { flushSync: true })}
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
