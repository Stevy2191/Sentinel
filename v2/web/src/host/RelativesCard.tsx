import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Picker } from '../list/Picker'
import type { Picked } from '../list/picking'
import { LIVE } from '../live/live'
import { StateBadge } from '../status/StateBadge'
import type { HostState } from '../status/states'
import { Button, Card, Checkbox, Modal, ScrollBox } from '../ui'
import { AroundDialog } from './AroundDialog'
import { connections, useAround, waiting } from './around'
import type { Host } from './host'

interface Relative {
  id: number
  name: string
  state: HostState | null
  source: 'person' | 'links' | 'traceroute' | 'hypervisor'
}

interface Relatives {
  parents: Relative[]
  children: Relative[]
  /** Outside the person's sites. */
  hidden: number
}

/** What to leave out when choosing. */
interface Choices {
  not_parents: number[]
  not_children: number[]
  /** Behind another host already, and not behind this one. */
  elsewhere: { id: number; behind: string[] }[]
}

type Side = 'parents' | 'children'

const TEXTS: Record<Side, { title: string; about: string; most: number }> = {
  parents: { title: 'Reached through', about: 'While all of these are down, this host is unreachable, and nobody is told about it.', most: 20 },
  children: { title: 'Behind it', about: 'While this host is down, hosts that are reached only through it are unreachable, and nobody is told about them.', most: 1000 },
}

/** The hosts next to this one on the way from Sentinel. */
export function RelativesCard({ host }: { host: Host }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [editing, setEditing] = useState<Side | null>(null)
  const next = useQuery({ queryKey: ['host', host.id, 'relatives'], queryFn: ({ signal }) => api<Relatives>('GET', `/hosts/${host.id}/relatives`, undefined, signal), meta: LIVE })
  const around = useAround(host.id, mayEdit)
  const [looking, setLooking] = useState(false)
  const found = waiting(around.data)
  const list = (side: Side) => (
    <div>
      <div className="mb-1 flex items-baseline gap-3">
        <h3 className="text-sm text-muted">{TEXTS[side].title}</h3>
        {next.data?.[side].length === 0 && <p className="text-sm">{side === 'parents' ? 'Directly' : 'Nothing'}</p>}
        {mayEdit && next.data && (
          <button type="button" aria-label={`Change what is under "${TEXTS[side].title}"`} className="ml-auto text-sm text-brand hover:underline" onClick={() => setEditing(side)}>
            Change
          </button>
        )}
      </div>
      {next.data?.[side].length === 0 ? (
        null
      ) : (
        <ScrollBox label={TEXTS[side].title}>
          <ul className="space-y-1.5 text-sm">
            {next.data?.[side].map((r) => (
              <li key={r.id} className="flex items-center gap-3">
                <Link to={`/hosts/${r.id}`} className="min-w-0 break-words text-brand hover:underline">
                  {r.name}
                </Link>
                {r.state && r.state !== 'up' && <StateBadge of="host" state={r.state} />}
                {side === 'parents' && r.source !== 'person' && <span className="ml-auto shrink-0 text-xs text-muted">Found by Sentinel</span>}
              </li>
            ))}
          </ul>
        </ScrollBox>
      )}
    </div>
  )
  return (
    <Card tight title="Place in the network">
      {next.isError && !next.data ? (
        <p className="text-sm text-muted">Could not load it: {next.error.message}</p>
      ) : !next.data ? (
        <div className="h-16 animate-pulse rounded bg-raised" />
      ) : (
        <>
          <div className="grid gap-3">
            {list('parents')}
            {list('children')}
          </div>
          {!!around.data?.near.length && (
            <div className="mt-3">
              <Button size="sm" variant={found > 0 ? 'primary' : 'secondary'} onClick={() => setLooking(true)}>
                {found > 0 ? `${connections(found)} found. Look at ${found === 1 ? 'it' : 'them'}` : 'How it is connected'}
              </Button>
            </div>
          )}
          {next.data.hidden > 0 && <p className="mt-3 text-sm text-muted">{next.data.hidden} more outside your sites</p>}
        </>
      )}
      {looking && around.data && <AroundDialog host={host} around={around.data} onClose={() => setLooking(false)} />}
      {editing && next.data && <RelativesDialog host={host} side={editing} now={next.data[editing]} onClose={() => setEditing(null)} />}
    </Card>
  )
}

function RelativesDialog({ host, side, now, onClose }: { host: Host; side: Side; now: Relative[]; onClose: () => void }) {
  const client = useQueryClient()
  const [picked, setPicked] = useState<Picked[]>(() => now.map(({ id, name }) => ({ id, name })))
  const [all, setAll] = useState(false)
  const choices = useQuery({ queryKey: ['host', host.id, 'relatives', 'choices'], queryFn: ({ signal }) => api<Choices>('GET', `/hosts/${host.id}/relatives/choices`, undefined, signal) })
  const elsewhere = new Map(side === 'children' ? choices.data?.elsewhere.map((e) => [e.id, e.behind]) : [])
  const loops = side === 'parents' ? choices.data?.not_parents : choices.data?.not_children
  const without = [host.id, ...(loops ?? []), ...(all ? [] : elsewhere.keys())]
  const text = TEXTS[side]
  const save = useMutation({
    mutationFn: () => api('PUT', `/hosts/${host.id}/relatives`, { [side]: picked.map((p) => p.id) }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={side === 'parents' ? `What is ${host.name} reached through?` : `What is behind ${host.name}?`}
      description={text.about}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate()}>
            Save
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        {choices.isPending ? (
          <div className="h-52 animate-pulse rounded bg-raised" />
        ) : (
          <Picker
            of="hosts"
            label="Find a host"
            picked={picked}
            onChange={setPicked}
            without={without}
            most={text.most}
            none={() => (elsewhere.size > 0 && !all ? 'Nothing found that is not behind another host yet.' : 'Nothing found.')}
            note={(h) => {
              const behind = elsewhere.get(h.id)
              return behind && `behind ${behind.join(' and ') || 'another host'}`
            }}
          />
        )}
        {elsewhere.size > 0 && (
          <Checkbox
            label={`Show hosts that are already behind another (${elsewhere.size.toLocaleString('en-US')})`}
            help="Only for a host with two ways in, such as one plugged into two switches."
            checked={all}
            onChange={(e) => setAll(e.target.checked)}
          />
        )}
        <FormError error={save.error} />
      </div>
    </Modal>
  )
}
