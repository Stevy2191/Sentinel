import { useEffect, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ApiError, api } from '../api/client'
import { Button, Checkbox, Modal, useToast } from '../ui'
import { CheckTable } from './CheckTable'
import { matchText, type ProfilePreview } from './profiles'

export interface Editing {
  title: string
  source: string
  hidden: boolean
  /** The one that is changed; its id stays. */
  id?: string
}

/** After the last key, before the file is looked at. */
const PAUSE = 500

const why = (e: Error | null) => (e instanceof ApiError ? (e.fields.source ?? e.message) : e?.message)

/** The file of a profile, and beside it what it would do. */
export function ProfileEditor({ start, onClose, onSaved }: { start: Editing; onClose: () => void; onSaved: (id: string) => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const [source, setSource] = useState(start.source)
  const [hidden, setHidden] = useState(start.hidden)
  const [asked, setAsked] = useState(source)
  useEffect(() => {
    const t = setTimeout(() => setAsked(source), PAUSE)
    return () => clearTimeout(t)
  }, [source])
  const look = useQuery({ queryKey: ['device-profiles', 'preview', asked], queryFn: ({ signal }) => api<ProfilePreview>('POST', '/device-profiles/preview', { source: asked }, signal), retry: false, gcTime: 0 })
  const p = look.data
  const current = asked === source && !look.isFetching
  const other = current && p && start.id !== undefined && p.id !== start.id
  const save = useMutation({
    mutationFn: (id: string) => api('PUT', `/device-profiles/${id}`, { source, hidden }),
    onSuccess: async (_, id) => {
      toast.push({ kind: 'success', title: `${p?.name ?? id} was saved` })
      await client.invalidateQueries({ queryKey: ['device-profiles'] })
      onSaved(id)
    },
  })
  const error = why(save.error ?? look.error)
  return (
    <Modal
      open
      onClose={onClose}
      size="xl"
      title={start.title}
      footer={
        <>
          <div className="mr-auto">
            <Checkbox label="Hidden: no device gets it, so it can be tried first" checked={hidden} onChange={(e) => setHidden(e.target.checked)} />
          </div>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} disabled={!current || !p || !!other} onClick={() => p && save.mutate(p.id)}>
            Save
          </Button>
        </>
      }
    >
      <div className="grid gap-5 lg:grid-cols-2">
        <label className="flex min-w-0 flex-col gap-1.5 text-sm font-medium">
          File
          <textarea
            value={source}
            onChange={(e) => {
              setSource(e.target.value)
              save.reset()
            }}
            spellCheck={false}
            wrap="off"
            aria-invalid={!!error}
            className="h-96 w-full resize-none rounded-md border border-line bg-bg p-3 font-mono text-xs font-normal leading-relaxed aria-[invalid=true]:border-crit"
          />
        </label>
        <section aria-label="What it would do" className="max-h-[26rem] min-w-0 space-y-3 overflow-y-auto text-sm" aria-busy={!current}>
          {error && (!save.isPending && (current || save.isError)) ? (
            <p role="alert" className="break-words text-crit">
              {error}
            </p>
          ) : !p ? (
            <div className="h-60 animate-pulse rounded bg-raised" />
          ) : (
            <>
              <h3 className="font-semibold">{p.name}</h3>
              {other && (
                <p role="alert" className="text-crit">
                  The id has to stay {start.id}. To make another profile, use Copy.
                </p>
              )}
              {p.replaces && start.id === undefined && <p className="text-warn">▲ Takes the place of your profile {p.id}.</p>}
              <p>✓ It only reads. A profile has no commands.</p>
              <div>
                <p className="text-muted">Given to</p>
                {p.matches.length ? p.matches.map(matchText).map((m) => <p key={m} className="break-words">{m}</p>) : <p>No device by itself.</p>}
              </div>
              <div>
                <p className="text-muted">Hosts that get it</p>
                <p className="break-words">
                  {p.hosts_total === 0 ? (p.more_possible ? 'Known after the next look at each device.' : 'None now.') : p.hosts.map((h) => (h.profile && h.profile.id !== p.id ? `${h.name} (now ${h.profile.name})` : h.name)).join(', ')}
                  {p.hosts_total > p.hosts.length && ` and ${p.hosts_total - p.hosts.length} more`}
                  {p.hosts_total > 0 && p.more_possible && '. Others may follow.'}
                </p>
              </div>
              <CheckTable checks={p.checks} />
            </>
          )}
        </section>
      </div>
    </Modal>
  )
}
