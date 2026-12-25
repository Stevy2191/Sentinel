import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { Confirm } from '../feedback/Confirm'
import { ErrorState } from '../feedback/ErrorState'
import { save as saveFile } from '../graphs/export'
import { Time } from '../time/Time'
import { Button, Card, useToast } from '../ui'
import { Chip } from '../ui/Chip'
import { CheckTable } from './CheckTable'
import { TryDialog } from './TryDialog'
import { matchText, useProfile, type DeviceProfile } from './profiles'

interface ProfileCardProps {
  profile: DeviceProfile
  onEdit: (source: string) => void
  onCopy: (source: string) => void
  onGone: () => void
}

/** All that is in one profile. */
export function ProfileCard({ profile: p, onEdit, onCopy, onGone }: ProfileCardProps) {
  const client = useQueryClient()
  const toast = useToast()
  const mayChange = can(useMe(), 'settings.manage')
  const all = useProfile(p.id)
  const [open, setOpen] = useState<'try' | 'delete'>()
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/device-profiles/${p.id}`),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: `${p.name} was deleted` })
      onGone()
      await client.invalidateQueries({ queryKey: ['device-profiles'] })
    },
  })
  const source = all.data?.source
  const rows: Array<[string, string[]]> = [
    ['Given to', p.matches.length ? p.matches.map(matchText) : [p.id === 'generic' ? 'Any other device' : 'No device by itself, others build on it']],
    ['Builds on', p.extends ? [p.extends.name] : []],
  ]
  return (
    <Card
      title={p.name}
      detail={p.hidden ? <Chip kind="plain">Hidden</Chip> : undefined}
      actions={
        <div className="flex flex-wrap justify-end gap-2">
          {mayChange && !p.problem && (
            <Button size="sm" onClick={() => setOpen('try')}>
              Try on a host
            </Button>
          )}
          {source !== undefined && (
            <Button size="sm" onClick={() => saveFile(`${p.id}.yaml`, new Blob([source], { type: 'application/yaml' }))}>
              Export
            </Button>
          )}
          {mayChange && source !== undefined && (
            <Button size="sm" onClick={() => onCopy(source)}>
              Copy
            </Button>
          )}
          {mayChange && p.own && source !== undefined && (
            <Button size="sm" onClick={() => onEdit(source)}>
              Edit
            </Button>
          )}
          {mayChange && p.own && (
            <Button size="sm" onClick={() => setOpen('delete')}>
              Delete
            </Button>
          )}
        </div>
      }
      className="flex min-h-0 flex-col"
    >
      <div className="space-y-3 text-sm">
        {p.about && <p>{p.about}</p>}
        {p.problem && (
          <p role="alert" className="text-crit">
            ✕ It is not used: {p.problem}
          </p>
        )}
        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5">
          {rows
            .filter(([, v]) => v.length)
            .map(([k, v]) => (
              <div key={k} className="contents">
                <dt className="text-muted">{k}</dt>
                <dd className="min-w-0 break-words">
                  {v.map((line) => (
                    <span key={line} className="block">
                      {line}
                    </span>
                  ))}
                </dd>
              </div>
            ))}
          {p.saved_at !== null && (
            <div className="contents">
              <dt className="text-muted">Saved</dt>
              <dd>
                <Time at={p.saved_at} /> by {p.saved_by}
              </dd>
            </div>
          )}
        </dl>
      </div>
      <div className="mt-3 min-h-0 flex-1 overflow-y-auto">
        {all.data ? all.data.checks.length > 0 && <CheckTable checks={all.data.checks} /> : all.isError ? <ErrorState error={all.error} what="the profile" onRetry={() => void all.refetch()} /> : <div className="h-60 animate-pulse rounded bg-raised" />}
      </div>
      {open === 'try' && <TryDialog profile={p} onClose={() => setOpen(undefined)} />}
      {open === 'delete' && (
        <Confirm title={`Delete ${p.name}?`} action="Delete profile" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={() => setOpen(undefined)}>
          {p.hosts === 0 ? 'No host has it.' : `${p.hosts === 1 ? '1 host gets' : `${p.hosts} hosts get`} the next profile that fits. Checks that only this one has stop.`}
        </Confirm>
      )}
    </Card>
  )
}
