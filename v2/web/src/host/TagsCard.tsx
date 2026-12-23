import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { parseLabels, type Label } from '../inventory/labels'
import { useTagGroups } from '../inventory/queries'
import { Button, Card, Modal, TextInput } from '../ui'

interface HostTag {
  group_id: number
  group: string
  choice_id: number | null
  choice: string | null
  source: { kind: 'host' | 'automatic' | 'default' | 'site' } | { kind: 'folder'; folder_name: string } | null
}

type HostLabel = Label & { automatic: boolean }

function sourceOf(t: HostTag): string {
  switch (t.source?.kind) {
    case 'host':
      return 'set on this host'
    case 'folder':
      return `from folder ${t.source.folder_name}`
    case 'automatic':
      return 'found by Sentinel'
    case 'default':
      return 'default'
    case 'site':
      return 'from its folder'
    default:
      return ''
  }
}

/** What the host is, for filters, rules and routing. */
export function TagsCard({ host, className }: { host: number; className?: string }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [editing, setEditing] = useState(false)
  const tags = useQuery({ queryKey: ['host', host, 'tags'], queryFn: ({ signal }) => api<HostTag[]>('GET', `/hosts/${host}/tags`, undefined, signal) })
  const labels = useQuery({ queryKey: ['host', host, 'labels'], queryFn: ({ signal }) => api<HostLabel[]>('GET', `/hosts/${host}/labels`, undefined, signal) })
  const set = tags.data?.filter((t) => t.choice) ?? []
  const loaded = tags.data && labels.data
  return (
    <Card
      title="Tags and labels"
      className={className}
      actions={
        mayEdit &&
        loaded && (
          <Button size="sm" onClick={() => setEditing(true)}>
            Change
          </Button>
        )
      }
    >
      {tags.isError || labels.isError ? (
        <p className="text-sm text-muted">They could not be loaded: {(tags.error ?? labels.error)?.message}</p>
      ) : !loaded ? (
        <div className="h-16 animate-pulse rounded bg-raised" />
      ) : (
        <>
          <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
            {set.map((t) => (
              <div key={t.group_id} className="contents">
                <dt className="text-muted">{t.group}</dt>
                <dd>
                  {t.choice} <span className="text-xs text-muted">{sourceOf(t)}</span>
                </dd>
              </div>
            ))}
          </dl>
          {set.length === 0 && <p className="text-sm text-muted">No tags yet.</p>}
          {labels.data.length > 0 && (
            <p className="mt-3 flex flex-wrap gap-1.5" aria-label="Labels">
              {labels.data.map((l) => (
                <span key={l.key} title={l.automatic ? 'Set by Sentinel' : undefined} className="rounded-full bg-raised px-2.5 py-0.5 text-xs">
                  {l.key}:{l.value}
                </span>
              ))}
            </p>
          )}
        </>
      )}
      {editing && loaded && <TagsDialog host={host} tags={tags.data} labels={labels.data} onClose={() => setEditing(false)} />}
    </Card>
  )
}

const INHERIT = ''

function TagsDialog({ host, tags, labels, onClose }: { host: number; tags: HostTag[]; labels: HostLabel[]; onClose: () => void }) {
  const client = useQueryClient()
  const groups = useTagGroups()
  const own = (group: number) => tags.find((t) => t.group_id === group && t.source?.kind === 'host')?.choice_id
  const [picked, setPicked] = useState<Record<number, string>>({})
  const before = labels
    .filter((l) => !l.automatic)
    .map((l) => `${l.key}:${l.value}`)
    .join(', ')
  const [text, setText] = useState(before)
  const parsed = parseLabels(text)
  const save = useMutation({
    mutationFn: async () => {
      for (const [group, choice] of Object.entries(picked)) {
        const was = own(Number(group))
        if (choice === String(was ?? INHERIT)) continue
        if (choice === INHERIT) await api('DELETE', `/hosts/${host}/tags/${group}`)
        else await api('PUT', `/hosts/${host}/tags/${group}`, { choice_id: Number(choice) })
      }
      if (text !== before) await api('PUT', `/hosts/${host}/labels`, { labels: parsed.labels })
    },
    onSuccess: onClose,
    // Some may be saved even when one was refused.
    onSettled: () => client.invalidateQueries(),
  })
  return (
    <Modal
      open
      onClose={onClose}
      title="Tags and labels"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="host-tags" busy={save.isPending} disabled={!!parsed.error}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="host-tags"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <div className="grid gap-4 sm:grid-cols-2">
          {groups.data?.map((g) => (
            <label key={g.id} className="block space-y-1.5 text-sm font-medium">
              {g.name}
              <select
                value={picked[g.id] ?? String(own(g.id) ?? INHERIT)}
                onChange={(e) => setPicked({ ...picked, [g.id]: e.target.value })}
                className="h-10 w-full rounded-md border border-line bg-bg px-3 font-normal"
              >
                <option value={INHERIT}>From its folder, or automatic</option>
                {g.choices.map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.name}
                  </option>
                ))}
              </select>
            </label>
          ))}
        </div>
        <TextInput label="Labels" value={text} onChange={(e) => setText(e.target.value)} help="Your own key:value notes, separated by commas, such as rack:A1." error={parsed.error} />
        <FormError error={save.error} />
      </form>
    </Modal>
  )
}
