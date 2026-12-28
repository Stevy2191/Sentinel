import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { usePorts } from '../devices/ports'
import { FormError } from '../feedback/FormError'
import { SEVERITIES } from '../host/triggers'
import { Button, Modal, Select, TextInput } from '../ui'
import { useCircuits } from './circuits'
import { portOptions, useHostsNear } from './devices'
import { groupDraft, groupInput, memberName, withMember, type Group, type GroupDraft, type GroupMember } from './groups'

interface GroupDialogProps {
  site: { id: number; name: string }
  sites: Array<{ id: number; name: string }>
  /** The one to change; a new one when left out. */
  group?: Group
  onClose: () => void
}

const FORM = 'redundancy-group'
const OR_NOBODY = [{ value: '', label: 'Tell nobody' }, ...SEVERITIES]

export function GroupDialog({ site, sites, group, onClose }: GroupDialogProps) {
  const client = useQueryClient()
  const [draft, setDraft] = useState(() => groupDraft(group))
  const set = (part: Partial<GroupDraft>) => setDraft((d) => ({ ...d, ...part }))
  const save = useMutation({
    mutationFn: () => (group ? api('PUT', `/redundancy/${group.id}`, groupInput(draft)) : api('POST', `/folders/${site.id}/redundancy`, groupInput(draft))),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const change = (which: GroupMember, used_for: GroupMember['used_for']) => set({ members: draft.members.map((m) => (m === which ? { ...m, used_for } : m)) })
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={group ? `Edit ${group.name}` : 'Add a redundancy group'}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={FORM} busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id={FORM}
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={100} value={draft.name} onChange={(e) => set({ name: e.target.value })} help="Such as Internet, or Link to Annex." error={error('name')} />
        <fieldset>
          <legend className="mb-1.5 text-sm font-medium">What backs each other up</legend>
          <ul aria-label="In the group" className="max-h-60 space-y-2 overflow-y-auto">
            {draft.members.map((m) => (
              <li key={`${m.kind}:${m.id}`} className="flex items-center gap-2 rounded-md border border-line bg-bg py-1.5 pl-3 pr-1.5 text-sm">
                <span className="min-w-0 flex-1 break-words">
                  {memberName(m)} <span className="text-muted">{m.kind}</span>
                </span>
                <select aria-label={`${memberName(m)} is`} value={m.used_for} onChange={(e) => change(m, e.target.value as GroupMember['used_for'])} className="h-8 rounded-md border border-line bg-bg px-2">
                  <option value="primary">Primary</option>
                  <option value="backup">Backup</option>
                </select>
                <Button size="sm" variant="ghost" aria-label={`Take out ${memberName(m)}`} onClick={() => set({ members: draft.members.filter((o) => o !== m) })}>
                  ✕
                </Button>
              </li>
            ))}
          </ul>
          <AddMember site={site.id} members={draft.members} onChange={(members) => set({ members })} />
          {error('members') && (
            <p role="alert" className="mt-1 text-sm text-crit">
              {error('members')}
            </p>
          )}
        </fieldset>
        <TextInput
          label="Watch the route to (optional)"
          maxLength={255}
          value={draft.route_to}
          onChange={(e) => set({ route_to: e.target.value })}
          help="An address on the other side, such as a server at Annex. Sentinel traces the route to it every minute and warns when it goes over a backup."
          error={error('route_to')}
        />
        <div className="grid gap-4 sm:grid-cols-2">
          <Select label="When one is down" value={draft.one_down} onChange={(e) => set({ one_down: e.target.value })} options={OR_NOBODY} error={error('one_down')} />
          <Select label="When it runs on a backup" value={draft.on_backup} onChange={(e) => set({ on_backup: e.target.value })} options={OR_NOBODY} error={error('on_backup')} />
          <Select label="When all are down" value={draft.all_down} onChange={(e) => set({ all_down: e.target.value })} options={SEVERITIES} error={error('all_down')} />
          <Select
            label="What that cuts off"
            value={draft.cuts_off}
            onChange={(e) => set({ cuts_off: e.target.value })}
            options={[{ value: '', label: 'No site' }, ...sites.map((s) => ({ value: String(s.id), label: s.name }))]}
            help="One problem for that site, instead of one for each host there."
            error={error('cuts_off')}
          />
        </div>
        <FormError error={save.error} shown={['name', 'members', 'one_down', 'on_backup', 'all_down', 'cuts_off', 'route_to']} />
      </form>
    </Modal>
  )
}

/** A circuit goes in at once; of a device you can choose a port. */
function AddMember({ site, members, onChange }: { site: number; members: GroupMember[]; onChange: (members: GroupMember[]) => void }) {
  const circuits = useCircuits(site)
  const hosts = useHostsNear(site)
  const [host, setHost] = useState('')
  const [port, setPort] = useState('')
  const ports = usePorts(Number(host), host !== '')
  const device = hosts.find((h) => String(h.id) === host)
  const pick = (value: string) => {
    const [kind, id] = value.split(':')
    const circuit = kind === 'circuit' && circuits.data?.find((c) => String(c.id) === id)
    if (circuit) onChange(withMember(members, { kind: 'circuit', id: circuit.id, name: circuit.name, used_for: circuit.used_for }))
    setHost(kind === 'host' ? (id ?? '') : '')
    setPort('')
  }
  const add = () => {
    if (!device) return
    const chosen = ports.data?.find((p) => String(p.id) === port)
    onChange(withMember(members, chosen ? { kind: 'port', id: chosen.id, name: `${device.name} ${chosen.name}` } : { kind: 'host', id: device.id, name: device.name }))
    setHost('')
  }
  const inIt = (kind: GroupMember['kind'], id: number) => members.some((m) => m.kind === kind && m.id === id)
  return (
    <div className="mt-2 flex flex-wrap items-end gap-2 [&>*:not(button)]:min-w-40 [&>*:not(button)]:flex-1">
      <Select
        label="Add"
        value={host && `host:${host}`}
        onChange={(e) => pick(e.target.value)}
        options={[
          { value: '', label: 'A circuit, port or host…' },
          ...(circuits.data ?? []).filter((c) => !inIt('circuit', c.id)).map((c) => ({ value: `circuit:${c.id}`, label: `${c.name} (circuit)` })),
          ...hosts.map((h) => ({ value: `host:${h.id}`, label: h.name })),
        ]}
      />
      {device && (
        <>
          <Select label="Port" value={port} onChange={(e) => setPort(e.target.value)} options={[{ value: '', label: 'The whole device' }, ...portOptions(ports.data, port)]} />
          <Button onClick={add}>Add</Button>
        </>
      )}
    </div>
  )
}
