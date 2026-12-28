import { useMemo, useState } from 'react'
import { useSearchParams } from 'react-router'
import { MediaCard } from '../alerts/MediaCard'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { cx } from '../ui'
import { usePeople } from '../users/access'
import { useUserGroups } from '../users/user-groups'

/** How each person is reached, and for what. */
export function UsersMedia() {
  const people = usePeople()
  const groups = useUserGroups()
  const [params, setParams] = useSearchParams()
  const [text, setText] = useState('')
  const rows = useMemo(
    () =>
      people.data
        ?.filter((p) => !p.disabled)
        .map((p) => ({
          id: p.id,
          name: p.display_name || p.username,
          groups: (groups.data ?? [])
            .filter((g) => g.members.some((m) => m.id === p.id))
            .map((g) => g.name)
            .join(', '),
        }))
        .sort((a, b) => a.name.localeCompare(b.name)),
    [people.data, groups.data],
  )
  const shown = rows?.filter((p) => `${p.name} ${p.groups}`.toLowerCase().includes(text.trim().toLowerCase()))
  const person = rows?.find((p) => String(p.id) === params.get('person')) ?? rows?.[0]
  if (people.isError && !people.data) return <ErrorState error={people.error} what="the people" onRetry={() => void people.refetch()} />
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader title="Users and media" />
      <div className="grid min-h-0 flex-1 gap-5 lg:grid-cols-[minmax(18rem,2fr)_minmax(0,3fr)]">
        <section aria-label="People" className="flex min-h-0 flex-col rounded-xl border border-line bg-surface p-3 max-lg:max-h-80">
          <input type="search" value={text} onChange={(e) => setText(e.target.value)} placeholder="Name or group" aria-label="Name or group" className="mb-2 h-10 rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted/70" />
          <ul className="min-h-0 flex-1 overflow-y-auto">
            {shown?.map((p) => (
              <li key={p.id}>
                <button type="button" aria-current={p.id === person?.id || undefined} onClick={() => setParams({ person: String(p.id) }, { replace: true, flushSync: true })} className={cx('w-full rounded-lg px-3 py-2 text-left text-sm hover:bg-raised', p.id === person?.id && 'bg-raised')}>
                  <span className="block break-words font-medium">{p.name}</span>
                  {p.groups && <span className="block break-words text-muted">{p.groups}</span>}
                </button>
              </li>
            ))}
          </ul>
          {shown?.length === 0 && <p className="px-3 pb-2 text-sm text-muted">Nobody matches.</p>}
        </section>
        {person && <MediaCard key={person.id} title={person.name} user={person.id} className="min-h-0 overflow-y-auto" />}
      </div>
    </div>
  )
}
