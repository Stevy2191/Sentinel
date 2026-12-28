import { useState } from 'react'
import { Time } from '../time/Time'
import { Button, Card } from '../ui'
import { Chip } from '../ui/Chip'
import type { UserGroup } from '../users/user-groups'
import { CoverDialog } from './CoverDialog'
import { onDuty, turnText, type Duty, type OnCall, type Rotation } from './on-call'
import { RotationDialog } from './RotationDialog'

type Dialog = { kind: 'new' } | { kind: 'edit' | 'cover'; group: number }

function Who({ duty: d, group }: { duty: Duty; group: string }) {
  return (
    <>
      <span className="font-medium">{d.name ?? 'Someone who left'}</span>
      {d.cover_id !== null && <span className="text-muted"> (cover)</span>}
      {d.absent && <span className="block text-warn">▲ Cannot be told: alerts go to all of {group}</span>}
    </>
  )
}

/** Who takes turns, by user group. */
export function Rotations({ onCall, groups }: { onCall: OnCall; groups: UserGroup[] }) {
  const [dialog, setDialog] = useState<Dialog | null>(null)
  const close = () => setDialog(null)
  const free = groups.filter((g) => !onCall.rotations.some((r) => r.group_id === g.id))
  // By id, so that an open dialog follows what was saved.
  const at = dialog && dialog.kind !== 'new' ? onCall.rotations.find((r) => r.group_id === dialog.group) : undefined
  return (
    <Card
      title="Rotations"
      detail={!onCall.enabled && <Chip kind="plain">Not in use</Chip>}
      actions={
        <Button size="sm" disabled={free.length === 0} title={free.length === 0 ? (groups.length === 0 ? 'Add a user group first' : 'Every group has one') : undefined} onClick={() => setDialog({ kind: 'new' })}>
          + Rotation
        </Button>
      }
    >
      {onCall.rotations.length === 0 ? (
        <p className="text-sm text-muted">The people of a group take turns. An action that tells “whoever is on call” reaches one of them instead of the whole group.</p>
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full text-sm" aria-label="Rotations">
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="py-2 pr-3 font-medium">Group</th>
                <th className="px-3 py-2 font-medium">On duty</th>
                <th className="px-3 py-2 font-medium">Until</th>
                <th className="px-3 py-2 font-medium">Next</th>
                <th className="py-2">
                  <span className="sr-only">Change</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {onCall.rotations.map((r) => (
                <Row key={r.group_id} rotation={r} onEdit={() => setDialog({ kind: 'edit', group: r.group_id })} onCover={() => setDialog({ kind: 'cover', group: r.group_id })} />
              ))}
            </tbody>
          </table>
        </div>
      )}
      {dialog?.kind === 'new' && <RotationDialog groups={free} onClose={close} />}
      {dialog?.kind === 'edit' && at && <RotationDialog rotation={at} groups={groups} onClose={close} />}
      {dialog?.kind === 'cover' && at && <CoverDialog rotation={at} group={groups.find((g) => g.id === at.group_id)} onClose={close} />}
    </Card>
  )
}

function Row({ rotation: r, onEdit, onCover }: { rotation: Rotation; onEdit: () => void; onCover: () => void }) {
  const now = onDuty(r)
  const next = r.plan.find((d) => Date.parse(d.starts_at) > Date.now())
  return (
    <tr className="border-b border-line/60 last:border-0">
      <td className="py-2.5 pr-3">
        <span className="font-semibold">{r.group}</span>
        <span className="block text-muted">{turnText(r.every_days)}</span>
      </td>
      <td className="px-3 py-2.5">{now ? <Who duty={now} group={r.group} /> : <span className="text-muted">Nobody yet: all of {r.group}</span>}</td>
      <td className="px-3 py-2.5">{now && <Time at={now.ends_at} />}</td>
      <td className="px-3 py-2.5">
        {next && (
          <>
            {next.name ?? 'Someone who left'}, <Time at={next.starts_at} />
          </>
        )}
      </td>
      <td className="whitespace-nowrap py-2 text-right">
        <Button size="sm" variant="ghost" aria-label={`Cover for ${r.group}`} onClick={onCover}>
          Cover
        </Button>{' '}
        <Button size="sm" aria-label={`Edit the rotation of ${r.group}`} onClick={onEdit}>
          Edit
        </Button>
      </td>
    </tr>
  )
}
