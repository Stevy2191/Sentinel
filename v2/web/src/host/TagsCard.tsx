import { useId, useState, type ReactNode } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { helpPath } from '../help/data'
import { parseLabels, type Label } from '../inventory/labels'
import { useTagGroups } from '../inventory/queries'
import { sourceOf, type HostTag } from '../tags/host-tags'
import { Button, Card, Modal, TextInput } from '../ui'

type HostLabel = Label & { automatic: boolean }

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
        <div className="space-y-4">
          <Part title="Tags">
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
            {set.length === 0 && <p className="text-sm text-muted">None yet.</p>}
          </Part>
          <Part title="Labels">
            {labels.data.length === 0 ? (
              <p className="text-sm text-muted">None yet.</p>
            ) : (
              <p className="flex flex-wrap gap-1.5">
                {labels.data.map((l) => (
                  <span key={l.key} title={l.automatic ? 'Set by Sentinel' : undefined} className="rounded-full bg-raised px-2.5 py-0.5 text-xs">
                    {l.key}:{l.value}
                  </span>
                ))}
              </p>
            )}
          </Part>
        </div>
      )}
      {editing && loaded && <TagsDialog host={host} tags={tags.data} labels={labels.data} onClose={() => setEditing(false)} />}
    </Card>
  )
}

/** Tags or labels, under their own heading. */
function Part({ title, detail, children }: { title: string; detail?: string; children: ReactNode }) {
  const id = useId()
  return (
    <section aria-labelledby={id} className="space-y-2">
      <h3 id={id} className="text-sm font-semibold">
        {title}
      </h3>
      {detail && <p className="text-sm text-muted">{detail}</p>}
      {children}
    </section>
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
        className="space-y-6"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <Part title="Tags" detail="Pick one choice for each. Alerts, downtimes and ticket rules use them.">
          <div className="grid gap-4 pt-1 sm:grid-cols-2">
            {groups.data?.map((g) => (
              <label key={g.id} className="block space-y-1.5 text-sm font-medium">
                {g.name}
                <select
                  value={picked[g.id] ?? String(own(g.id) ?? INHERIT)}
                  onChange={(e) => setPicked({ ...picked, [g.id]: e.target.value })}
                  className="h-10 w-full rounded-md border border-line bg-bg px-3 font-normal"
                >
                  <option value={INHERIT}>Folder or automatic</option>
                  {g.choices.map((c) => (
                    <option key={c.id} value={c.id}>
                      {c.name}
                    </option>
                  ))}
                </select>
              </label>
            ))}
          </div>
        </Part>
        <Part title="Labels" detail="Your own notes, to find and group hosts by.">
          <TextInput label="Labels as key:value, separated by commas" placeholder="rack:A1, app:dns" value={text} onChange={(e) => setText(e.target.value)} error={parsed.error} />
        </Part>
        <p className="text-sm">
          <Link to={helpPath('tags-and-labels', 'tag-or-label')} target="_blank" className="text-brand hover:underline">
            When to use a tag or a label
          </Link>
        </p>
        <FormError error={save.error} />
      </form>
    </Modal>
  )
}
