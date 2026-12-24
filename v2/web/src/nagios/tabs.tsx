import type { ReactNode } from 'react'
import { folderPath, type Folder } from '../inventory/queries'
import type { Person } from '../users/access'
import { ScrollBox, STICKY_HEAD, cx } from '../ui'
import { OutcomeChip } from './OutcomeChip'
import { kindNames, reasonText, type CommandChoice, type Plan } from './plan'

const SELECT = 'h-8 w-full min-w-28 max-w-56 rounded-md border border-line bg-bg px-2 text-sm'

function List({ label, head, children, empty }: { label: string; head: string[]; children: ReactNode; empty: string | false }) {
  if (empty) return <p className="text-sm text-muted">{empty}</p>
  return (
    <ScrollBox label={`List of ${label.toLowerCase()}`}>
      <table className="w-full text-sm" aria-label={label}>
        <thead className={cx('text-left text-xs text-muted', STICKY_HEAD)}>
          <tr>
            {head.map((h, i) => (
              <th key={i} className="px-3 py-2 font-medium">
                {h}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </ScrollBox>
  )
}

const ROW = 'border-t border-line/60 align-top'
const CELL = 'break-words px-3 py-2'

/** What becomes of each Nagios command. */
export function CommandsTab({ plan, onChoice }: { plan: Plan; onChoice: (command: string, choice: CommandChoice) => void }) {
  return (
    <List label="Commands" head={['Nagios command', 'In Sentinel', 'Checks', 'Not coming over', 'Do']} empty={plan.commands.length === 0 && 'No checks in these files.'}>
      {plan.commands.map((c) => (
        <tr key={c.name} className={ROW}>
          <td className={cx(CELL, 'font-mono text-xs leading-5')}>{c.name || 'none'}</td>
          <td className={CELL}>{kindNames(c.kinds)}</td>
          <td className={cx(CELL, 'whitespace-nowrap tabular-nums')}>
            {c.over} of {c.checks}
          </td>
          <td className={cx(CELL, 'text-muted')}>
            {c.reasons.map((r) => (
              <p key={`${r.waits_for}${r.text}`}>
                {reasonText(r)}
                {c.reasons.length > 1 && ` (${r.checks})`}
              </p>
            ))}
          </td>
          <td className={CELL}>
            <select aria-label={`What to do with ${c.name}`} className={SELECT} value={c.choice} onChange={(e) => onChoice(c.name, e.target.value as CommandChoice)}>
              <option value="auto">Bring over</option>
              <option value="skip">Leave out</option>
              {(c.reasons.length > 0 || c.choice === 'push') && <option value="push">Push check instead</option>}
            </select>
          </td>
        </tr>
      ))}
    </List>
  )
}

/** Host groups, and the folder their hosts go to. */
export function GroupsTab({ plan, folders, onFolder }: { plan: Plan; folders: Folder[]; onFolder: (group: string, folder: number | null) => void }) {
  return (
    <List label="Host groups" head={['Host group', 'Hosts', 'Put its hosts in', '']} empty={plan.host_groups.length === 0 && 'No host groups in these files.'}>
      {plan.host_groups.map((g) => (
        <tr key={g.name} className={ROW}>
          <td className={CELL}>
            <span className="font-semibold">{g.name}</span>
            {g.description && <p className="text-xs text-muted">{g.description}</p>}
          </td>
          <td className={cx(CELL, 'tabular-nums')}>{g.hosts}</td>
          <td className={CELL}>
            <select aria-label={`Folder for ${g.name}`} className={SELECT} value={g.folder_id ?? ''} onChange={(e) => onFolder(g.name, e.target.value ? Number(e.target.value) : null)}>
              <option value="">The usual folder</option>
              {folders.map((f) => (
                <option key={f.id} value={f.id}>
                  {folderPath(f)}
                </option>
              ))}
            </select>
          </td>
          <td className={cx(CELL, 'text-right')}>
            <OutcomeChip outcome={g.outcome} />
          </td>
        </tr>
      ))}
    </List>
  )
}

/** Contacts, whose account each is, and the groups made of them. */
export function PeopleTab({ plan, people, onPerson }: { plan: Plan; people: Person[]; onPerson: (contact: string, user: number | null) => void }) {
  return (
    <div className="grid items-start gap-6 xl:grid-cols-2">
      <List label="Contacts" head={['Contact', 'Account in Sentinel']} empty={plan.contacts.length === 0 && 'No contacts in these files.'}>
        {plan.contacts.map((c) => (
          <tr key={c.name} className={ROW}>
            <td className={CELL}>
              <span className="font-semibold">{c.name}</span>
              <p className="text-xs text-muted">{[c.alias, c.email].filter((t) => t && t !== c.name).join(', ')}</p>
            </td>
            <td className={CELL}>
              <select aria-label={`Account of ${c.name}`} className={SELECT} value={c.user_id ?? ''} onChange={(e) => onPerson(c.name, e.target.value ? Number(e.target.value) : null)}>
                <option value="">Nobody</option>
                {people.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.display_name || p.username}
                  </option>
                ))}
              </select>
            </td>
          </tr>
        ))}
      </List>
      <List label="Contact groups" head={['Contact group', 'People', '']} empty={plan.user_groups.length === 0 && 'No contact groups in these files.'}>
        {plan.user_groups.map((g) => (
          <tr key={g.name} className={ROW}>
            <td className={cx(CELL, 'font-semibold')}>{g.name}</td>
            <td className={CELL}>
              {g.members.join(', ')}
              {g.missing.length > 0 && <p className="text-xs text-muted">No account: {g.missing.join(', ')}</p>}
            </td>
            <td className={cx(CELL, 'text-right')}>
              <OutcomeChip outcome={g.outcome} />
            </td>
          </tr>
        ))}
      </List>
    </div>
  )
}

export function PeriodsTab({ plan }: { plan: Plan }) {
  return (
    <List label="Time periods" head={['Time period', '', '']} empty={plan.time_periods.length === 0 && 'No time periods in these files.'}>
      {plan.time_periods.map((p) => (
        <tr key={p.name} className={ROW}>
          <td className={cx(CELL, 'font-semibold')}>{p.name}</td>
          <td className={cx(CELL, 'text-muted')}>
            {p.notes.map((n) => (
              <p key={n}>{n}</p>
            ))}
          </td>
          <td className={cx(CELL, 'text-right')}>
            <OutcomeChip outcome={p.outcome} />
          </td>
        </tr>
      ))}
    </List>
  )
}

/** Lines that could not be read. */
export function UnreadTab({ plan }: { plan: Plan }) {
  return (
    <List label="Not read" head={['File', 'Line', 'Why']} empty={plan.warnings.length === 0 && 'Everything was read.'}>
      {plan.warnings.map((w, i) => (
        <tr key={i} className={ROW}>
          <td className={cx(CELL, 'break-all')}>{w.file}</td>
          <td className={cx(CELL, 'tabular-nums')}>{w.line || ''}</td>
          <td className={CELL}>{w.text}</td>
        </tr>
      ))}
    </List>
  )
}
