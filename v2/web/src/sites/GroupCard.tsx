import { Link } from 'react-router'
import { TONES } from '../status/states'
import { Card, cx } from '../ui'
import { Chip } from '../ui/Chip'
import { MEMBER_STATES, memberName, routeText, useGroup } from './groups'

/** What is in a redundancy group and what of it is used now, for its check. */
export function GroupCard({ id }: { id: number }) {
  const group = useGroup(id).data
  if (!group) return null
  return (
    <Card
      title="What backs each other up"
      actions={
        <Link to={`/sites/${group.site_id}`} className="text-brand hover:underline">
          Open the site
        </Link>
      }
    >
      <ul aria-label="In the group" className="grid md:max-h-60 gap-3 overflow-y-auto sm:grid-cols-2">
        {group.members.map((m) => {
          const look = MEMBER_STATES[m.state]
          return (
            <li key={`${m.kind}:${m.id}`} className={cx('rounded-lg border bg-bg px-4 py-3 text-sm', m.in_use ? 'border-brand' : 'border-line')}>
              <div className="flex flex-wrap items-center gap-2">
                <span title={look.name} className={cx('whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold', TONES[look.tone])}>
                  <span aria-hidden>{look.icon}</span> {look.word}
                </span>
                {m.host_id === null ? (
                  <span className="min-w-0 break-words font-medium">{memberName(m)}</span>
                ) : (
                  <Link to={`/hosts/${m.host_id}`} title="Open the device" className="min-w-0 break-words font-medium hover:underline">
                    {memberName(m)}
                  </Link>
                )}
                {m.in_use && <Chip kind="brand">In use</Chip>}
              </div>
              <p className="mt-1 text-xs text-muted">{m.used_for === 'primary' ? 'Primary' : 'Backup'}</p>
            </li>
          )
        })}
      </ul>
      {group.route_to && <p className="mt-3 text-sm text-muted">{routeText(group)}</p>}
    </Card>
  )
}
