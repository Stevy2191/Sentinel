import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { stepsText, type Action, type Names } from '../alerts/actions'
import { periodText, type TimePeriod } from '../settings/time-periods'
import { Card } from '../ui'
import type { UserGroup } from '../users/user-groups'

interface Props {
  groups: UserGroup[]
  periods: TimePeriod[]
  actions: Action[]
  names: Names
}

const LINK = 'text-brand hover:underline'

/** Groups, hours and actions in one place, each with the way to change it. */
export function HowAlertsGo({ groups, periods, actions, names }: Props) {
  const used = actions.filter((a) => a.enabled)
  return (
    <Card title="How alerts reach your team">
      <div className="grid gap-6 text-sm lg:grid-cols-3">
        <Part title="Groups" to="/admin/users?tab=groups" link="Edit groups">
          {groups.map((g) => [g.name, g.members.map((m) => m.name).join(', ') || 'Nobody'])}
        </Part>
        <Part title="Day and night" to="/admin/settings" link="Edit hours">
          {periods.filter((p) => p.built_in !== 'always').map((p) => [p.name, `${periodText(p, periods)}${p.now ? ' (now)' : ''}`])}
        </Part>
        <Part title="Claim and escalate" to="/alerting/actions" link="Edit actions">
          {[['Claim', 'Whoever acknowledges first has it'], ...used.map((a) => [a.name, stepsText(a, names)])]}
        </Part>
      </div>
    </Card>
  )
}

function Part({ title, to, link, children }: { title: string; to: string; link: string; children: string[][] }): ReactNode {
  return (
    <section aria-label={title} className="flex min-w-0 flex-col gap-2">
      <h3 className="flex items-baseline justify-between text-muted">
        {title}
        <Link to={to} className={LINK}>
          {link}
        </Link>
      </h3>
      <dl className="md:max-h-60 space-y-2 overflow-y-auto">
        {children.map(([name, text]) => (
          <div key={name} className="grid grid-cols-[8rem_minmax(0,1fr)] gap-x-3">
            <dt className="break-words text-muted">{name}</dt>
            <dd className="break-words">{text}</dd>
          </div>
        ))}
        {children.length === 0 && <p className="text-muted">None yet</p>}
      </dl>
    </section>
  )
}
