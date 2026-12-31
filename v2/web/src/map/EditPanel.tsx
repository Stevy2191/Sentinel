import { useState, type FormEvent, type ReactNode } from 'react'
import { Link } from 'react-router'
import { portState, usePorts } from '../devices/ports'
import { useHostServices } from '../host/host'
import { Time } from '../time/Time'
import { Button, Card, Checkbox, Select, TextInput } from '../ui'
import { again, cleared, confirmed, describe, isUnsaved, MOST, movedHosts, portChoices, without, withMore, type Change, type Pending } from './edit'
import { isReached, lineOf, nameOf, type Chosen, type MapLink, type NetworkMap } from './map'
import type { Editing } from './use-editing'

const PANEL = 'max-h-full overflow-y-auto shadow-2xl'

/** Something new that needs words before it is on the map. */
export type Draft = { tool: 'note'; make: (words: string) => Change } | { tool: 'zone'; make: (words: string) => Change } | { tool: 'link'; from: number; to: number }

interface EditPanelProps {
  editing: Editing
  chosen: Chosen
  draft: Draft | null
  onDone: () => void
}

/** At the right of the map while it is edited: what was clicked, or
 * everything that was changed by hand. */
export function EditPanel({ editing, chosen, draft, onDone }: EditPanelProps) {
  const { map, saved, change } = editing
  const close = (
    <Button size="sm" aria-label="Close" title="Close" onClick={onDone}>
      ✕
    </Button>
  )
  const run = async (to: (p: Pending) => Pending) => {
    if (await change(to)) onDone()
  }
  if (draft?.tool === 'link') return <LinkForm key={`${draft.from} ${draft.to}`} map={map} from={draft.from} to={draft.to} busy={editing.busy !== null} close={close} onSave={(c) => void run((p) => withMore(p, c))} />
  if (draft) {
    const note = draft.tool === 'note'
    return <WordsForm title={note ? 'New note' : 'New zone'} label={note ? 'Text' : 'Name'} most={note ? MOST.note : MOST.name} action="Add" words="" busy={editing.busy !== null} close={close} onSave={(w) => void run((p) => withMore(p, draft.make(w)))} />
  }
  if (chosen && ('note' in chosen || 'zone' in chosen)) {
    const id = 'note' in chosen ? chosen.note : chosen.zone
    const c = map.changes.find((x) => x.id === id)
    if (c) {
      const note = c.kind === 'note'
      return (
        <WordsForm
          key={id}
          title={note ? 'Note' : 'Zone'}
          label={note ? 'Text' : 'Name'}
          most={note ? MOST.note : MOST.name}
          action="Apply"
          words={c.words}
          busy={editing.busy !== null}
          close={close}
          onSave={(w) =>
            void run((p) => {
              const next = again(c, w)
              return next ? withMore(without(p, id), next) : p
            })
          }
        >
          <Button variant="danger" size="sm" onClick={() => void run((p) => without(p, id))}>
            Delete
          </Button>
        </WordsForm>
      )
    }
  }
  if (chosen && 'site' in chosen) {
    const site = map.sites.find((s) => s.id === chosen.site)
    if (site) {
      const chose = map.changes.find((c) => c.kind === 'center' && c.site_id === site.id)
      // Between two, there is no center.
      const can = map.sites.length > 2 && map.drawing.center !== site.id
      return (
        <NameForm key={site.id} title={site.name} thing={site} busy={editing.busy !== null} close={close} onSave={(name) => void run((p) => renamed(p, saved, { site_id: site.id }, name))}>
          {chose ? (
            <Button size="sm" title="The sites go back to where they were" onClick={() => void run((p) => without(p, chose.id))}>
              Undo center
            </Button>
          ) : (
            can && (
              <Button size="sm" title="The other sites go around it" onClick={() => void run((p) => withMore(p, { kind: 'center', site_id: site.id }))}>
                Put in the center
              </Button>
            )
          )}
        </NameForm>
      )
    }
  }
  if (chosen && 'device' in chosen) {
    const device = map.devices.find((d) => d.id === chosen.device)
    if (device) {
      return (
        <NameForm key={device.id} title={device.name} thing={device} busy={editing.busy !== null} close={close} onSave={(name) => void run((p) => renamed(p, saved, { host_id: device.id }, name))}>
          <Button size="sm" onClick={() => void run((p) => withMore(p, { kind: 'hide', host_id: device.id }))}>
            Hide on this map
          </Button>
          {movedHosts(map).has(device.id) && (
            <Button size="sm" title="It goes back to its own place" onClick={() => void run((p) => cleared(p, saved.changes, { kind: 'move', host_id: device.id }))}>
              Unpin
            </Button>
          )}
        </NameForm>
      )
    }
  }
  if (chosen && 'link' in chosen) {
    const line = lineOf(map.drawing, chosen.link)
    const links = map.links.filter((l) => line?.links.includes(l.id))
    if (links.length > 0) return <LinksCard key={chosen.link} map={map} links={links} busy={editing.busy !== null} close={close} onChange={(to) => void run(to)} />
  }
  return <Changes editing={editing} />
}

/** An empty name, or the real one, is no other name. */
function renamed(p: Pending, saved: NetworkMap, who: { host_id: number } | { site_id: number }, name: string): Pending {
  return name ? withMore(p, { kind: 'name', ...who, name }) : cleared(p, saved.changes, { kind: 'name', ...who })
}

function Form({ title, close, onSubmit, children }: { title: string; close: ReactNode; onSubmit: () => void; children: ReactNode }) {
  return (
    <Card className={PANEL} title={title} actions={close}>
      <form
        className="grid gap-4"
        onSubmit={(e: FormEvent) => {
          e.preventDefault()
          onSubmit()
        }}
      >
        {children}
      </form>
    </Card>
  )
}

interface FormProps {
  title: string
  busy: boolean
  close: ReactNode
  children?: ReactNode
}

function WordsForm({ title, label, most, action, words, busy, close, onSave, children }: FormProps & { label: string; most: number; action: string; words: string; onSave: (words: string) => void }) {
  const [text, setText] = useState(words)
  const now = text.trim()
  return (
    <Form title={title} close={close} onSubmit={() => now && now !== words && onSave(now)}>
      <TextInput label={label} value={text} maxLength={most} autoFocus onChange={(e) => setText(e.target.value)} />
      <div className="flex items-center gap-2">
        {children}
        <Button type="submit" variant="primary" size="sm" busy={busy} disabled={!now || now === words} className="ml-auto">
          {action}
        </Button>
      </div>
    </Form>
  )
}

function NameForm({ title, thing, busy, close, onSave, children }: FormProps & { thing: { name: string; label: string | null }; onSave: (name: string) => void }) {
  const [text, setText] = useState(thing.label ?? '')
  const now = text.trim() === thing.name ? '' : text.trim()
  const same = now === (thing.label ?? '')
  return (
    <Form title={title} close={close} onSubmit={() => !same && onSave(now)}>
      <TextInput label="Name on this map" placeholder={thing.name} value={text} maxLength={MOST.name} onChange={(e) => setText(e.target.value)} />
      <div className="flex items-center gap-2">
        {children}
        <Button type="submit" variant="primary" size="sm" busy={busy} disabled={same} className="ml-auto">
          Apply
        </Button>
      </div>
    </Form>
  )
}

const nameIn = (map: NetworkMap, id: number | null) => {
  const d = map.devices.find((x) => x.id === id)
  return d ? nameOf(d) : 'Another site'
}

function LinkForm({ map, from, to, busy, close, onSave }: { map: NetworkMap; from: number; to: number; busy: boolean; close: ReactNode; onSave: (c: Change) => void }) {
  const [ends, setEnds] = useState({ from, to })
  const [label, setLabel] = useState('')
  const [cable, setCable] = useState(false)
  const [ports, setPorts] = useState({ from: '', to: '' })
  const [service, setService] = useState('')
  const devices = [...map.devices].sort((a, b) => nameOf(a).localeCompare(nameOf(b), 'en', { numeric: true })).map((d) => ({ value: String(d.id), label: nameOf(d) }))
  const end = (which: 'from' | 'to', name: string) => (
    <div className="grid gap-2">
      <Select
        label={name}
        options={devices}
        value={String(ends[which])}
        onChange={(e) => {
          setEnds({ ...ends, [which]: Number(e.target.value) })
          setPorts({ ...ports, [which]: '' })
          setService('')
        }}
      />
      {cable && <PortSelect label={`Port of ${nameIn(map, ends[which])}`} host={ends[which]} value={ports[which]} onChange={(p) => setPorts({ ...ports, [which]: p })} />}
    </div>
  )
  return (
    <Form
      title="New link"
      close={close}
      onSubmit={() =>
        onSave({
          kind: 'link',
          ...ends,
          label: label.trim(),
          cable,
          ...(cable && ports.from && { from_port: Number(ports.from) }),
          ...(cable && ports.to && { to_port: Number(ports.to) }),
          ...(!cable && service && { service_id: Number(service) }),
        })
      }
    >
      {end('from', 'From')}
      {end('to', 'To')}
      {cable && <OnlyOneUp ends={ends} ports={ports} />}
      <TextInput label="Label" value={label} maxLength={MOST.name} onChange={(e) => setLabel(e.target.value)} />
      <Checkbox label="This is a cable" help="It shows on every map with both devices." checked={cable} onChange={(e) => setCable(e.target.checked)} />
      {!cable && <ServiceSelect hosts={[ends.from, ends.to]} map={map} value={service} onChange={setService} />}
      <Button type="submit" variant="primary" size="sm" busy={busy} disabled={ends.from === ends.to} className="justify-self-end">
        Add
      </Button>
    </Form>
  )
}

function PortSelect({ label, host, value, onChange }: { label: string; host: number; value: string; onChange: (port: string) => void }) {
  return <Select label={label} options={[{ value: '', label: 'Not known' }, ...portChoices(usePorts(host).data ?? [])]} value={value} onChange={(e) => onChange(e.target.value)} />
}

/** A cable is up at both ends or at none. */
function OnlyOneUp({ ends, ports }: { ends: { from: number; to: number }; ports: { from: string; to: string } }) {
  const [a, b] = [usePorts(ends.from).data?.find((p) => String(p.id) === ports.from), usePorts(ends.to).data?.find((p) => String(p.id) === ports.to)]
  if (!a || !b || portState(a) === portState(b) || ![a, b].some((p) => portState(p) === 'up')) return null
  const [up, down] = portState(a) === 'up' ? [a, b] : [b, a]
  return (
    <p role="status" className="text-sm text-warn">
      {down.name} is down, but {up.name} is up. The cable is probably in another port.
    </p>
  )
}

function ServiceSelect({ hosts: [a, b], map, value, onChange }: { hosts: [number, number]; map: NetworkMap; value: string; onChange: (service: string) => void }) {
  const [first, second] = [useHostServices(a).data?.items ?? [], useHostServices(b).data?.items ?? []]
  const options = [...first, ...(a === b ? [] : second)].map((s) => ({ value: String(s.id), label: `${nameIn(map, s.host.id)}: ${s.name}` }))
  return <Select label="Color it by" options={[{ value: '', label: 'Nothing' }, ...options]} value={value} onChange={(e) => onChange(e.target.value)} />
}

/** What a line stands for: drawn links can be changed, others only hidden. */
function LinksCard({ map, links, busy, close, onChange }: { map: NetworkMap; links: MapLink[]; busy: boolean; close: ReactNode; onChange: (to: (p: Pending) => Pending) => void }) {
  const [first] = links
  const reached = links.filter(isReached)
  const found = links.filter((l) => l.change_id === null && !isReached(l))
  const port = found.some((l) => l.basis === 'port')
  const guess = found.length > 0 && found.every((l) => l.basis === 'worked_out' && l.a.host_id !== null && l.b.host_id !== null)
  return (
    <Card className={PANEL} title={`${port ? 'Internet' : nameIn(map, first?.a.host_id ?? null)} to ${nameIn(map, first?.b.host_id ?? null)}`} actions={close}>
      <div className="grid gap-4 text-sm">
        {links
          .filter((l) => l.change_id !== null)
          .map((l) => (
            <DrawnLink key={l.id} map={map} link={l} busy={busy} onChange={onChange} />
          ))}
        {guess && (
          <>
            <p>Not certain. Sentinel worked it out from the MAC table of a switch.</p>
            {found.map((l) => (
              <p key={l.id} className="text-muted">
                Ports: {l.a.port ?? 'not known'} to {l.b.port ?? 'not known'}
              </p>
            ))}
          </>
        )}
        {reached.map((l) => (
          <div key={l.id} className="grid gap-2">
            <p>
              Sentinel has not seen this link. The line shows because <strong>Reached through</strong> of {nameIn(map, l.a.host_id)} says {nameIn(map, l.b.host_id)}. Change it on{' '}
              <Link to={`/hosts/${l.a.host_id}`} className="text-brand hover:underline">
                the host page
              </Link>
              .
            </p>
            <Button variant="primary" size="sm" className="justify-self-end" busy={busy} onClick={() => onChange((p) => withMore(p, ...confirmed(l)))}>
              Draw as a cable
            </Button>
          </div>
        ))}
        {port && <p className="text-muted">It shows as long as the role of its port is internet.</p>}
        {found.length > 0 && !port && (
          <div className="flex items-center gap-2">
            <Button size="sm" onClick={() => onChange((p) => withMore(p, ...found.map((l): Change => ({ kind: 'hide', link_id: l.id }))))}>
              Hide on this map
            </Button>
            {guess && (
              <Button variant="primary" size="sm" className="ml-auto" busy={busy} onClick={() => onChange((p) => withMore(p, ...found.flatMap(confirmed)))}>
                Confirm link
              </Button>
            )}
          </div>
        )}
      </div>
    </Card>
  )
}

function DrawnLink({ map, link: l, busy, onChange }: { map: NetworkMap; link: MapLink; busy: boolean; onChange: (to: (p: Pending) => Pending) => void }) {
  const change = map.changes.find((c) => c.id === l.change_id)
  const [label, setLabel] = useState(change?.words ?? '')
  const [service, setService] = useState(change?.service_id ? String(change.service_id) : '')
  const [a, b] = [change?.host_id ?? null, change?.other_id ?? null]
  if (!change || a === null || b === null) return null
  // A cable is kept as it is: only what is no cable is drawn again.
  const line = !change.cable
  const same = label.trim() === change.words && service === (change.service_id ? String(change.service_id) : '')
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        onChange((p) => withMore(without(p, change.id), { kind: 'link', from: a, to: b, label: label.trim(), cable: false, ...(service && { service_id: Number(service) }) }))
      }}
    >
      {line ? (
        <>
          <TextInput label="Label" value={label} maxLength={MOST.name} onChange={(e) => setLabel(e.target.value)} />
          <ServiceSelect hosts={[a, b]} map={map} value={service} onChange={setService} />
        </>
      ) : (
        <p>{[change.words, 'Cable drawn by hand'].filter(Boolean).join(' · ')}</p>
      )}
      <div className="flex items-center gap-2">
        <Button variant="danger" size="sm" onClick={() => onChange((p) => without(p, change.id))}>
          Delete
        </Button>
        {line && (
          <Button type="submit" variant="primary" size="sm" busy={busy} disabled={same} className="ml-auto">
            Apply
          </Button>
        )}
      </div>
    </form>
  )
}

function Changes({ editing }: { editing: Editing }) {
  const { map, change, busy } = editing
  const list = [...map.changes].reverse()
  return (
    <Card className={PANEL} title="Changed by hand" detail={list.length > 0 ? String(list.length) : undefined}>
      {list.length === 0 ? (
        <p className="text-sm text-muted">Nothing yet. Drag a device to move it, or click one to rename or hide it.</p>
      ) : (
        <ul aria-label="Changed by hand" className="max-h-96 divide-y divide-line/60 overflow-y-auto text-sm">
          {list.map((c) => (
            <li key={c.id} className="flex items-center gap-3 py-2 pr-2">
              <div className="min-w-0 flex-1">
                <div className="truncate" title={describe(c)}>
                  {describe(c)}
                </div>
                <div className="text-xs text-muted">
                  {isUnsaved(c.id) ? (
                    'Not saved yet'
                  ) : (
                    <>
                      {c.by}, <Time at={c.at} style="relative" />
                    </>
                  )}
                </div>
              </div>
              <Button size="sm" disabled={busy !== null} aria-label={`Undo: ${describe(c)}`} onClick={() => void change((p) => without(p, c.id))}>
                Undo
              </Button>
            </li>
          ))}
        </ul>
      )}
    </Card>
  )
}

