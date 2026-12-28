import { useOnCall } from '../oncall/on-call'
import { usePeople } from '../users/access'
import { useUserGroups } from '../users/user-groups'
import { newStep, ticketStep, type Names, type Recipient, type SendStep, type Step } from './actions'
import { Choose } from './Choose'
import type { Channel } from './media'

const NUMBER = 'h-10 w-20 rounded-md border border-line bg-bg px-3 text-sm'
const SELECT = 'h-10 min-w-0 rounded-md border border-line bg-bg px-3 text-sm'

interface Props {
  index: number
  value: Step
  onChange: (value: Step) => void
  /** Null for the only one. */
  onRemove: (() => void) | null
  channels: Channel[]
  names: Names
}

const keyOf = (r: Recipient) => (r.kind === 'everyone' ? 'everyone' : `${r.kind}:${r.id}`)
function recipient(key: string): Recipient {
  const [kind, id] = key.split(':')
  return kind === 'group' || kind === 'on_call' || kind === 'user' || kind === 'channel' ? { kind, id: Number(id) } : { kind: 'everyone' }
}

/** One step, read as a sentence. */
export function StepLine({ index, value, onChange, onRemove, channels, names }: Props) {
  return (
    <li aria-label={`Step ${index + 1}`} className="flex gap-3 py-3 text-sm">
      <span aria-hidden className="mt-1.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-raised font-semibold">
        {index + 1}
      </span>
      <div className="min-w-0 flex-1 space-y-2">
        {value.kind === 'send' ? (
          <Tell value={value} onChange={onChange} channels={channels} names={names} />
        ) : (
          <div className="flex min-h-10 flex-wrap items-center gap-2">
            <Start value={value} onChange={onChange} />
            <WhenAcknowledged value={value} onChange={onChange} />
          </div>
        )}
      </div>
      {onRemove && (
        <button type="button" aria-label={`Remove step ${index + 1}`} title="Remove" onClick={onRemove} className="h-8 rounded px-2 text-muted hover:bg-raised hover:text-fg">
          <span aria-hidden>✕</span>
        </button>
      )}
    </li>
  )
}

interface Part<T> {
  value: T
  onChange: (value: Step) => void
}

/** "After 5 min tell", or "open a ticket". */
function Start({ value: s, onChange }: Part<Step>) {
  return (
    <>
      <label className="flex items-center gap-2">
        After
        <input type="number" aria-label="Minutes after the problem began" required min={0} max={527_040} value={Number.isNaN(s.after_minutes) ? '' : s.after_minutes} onChange={(e) => onChange({ ...s, after_minutes: e.target.valueAsNumber })} className={NUMBER} />
      </label>
      min
      <select aria-label="What to do" value={s.kind} onChange={(e) => onChange(e.target.value === 'ticket' ? ticketStep(s.after_minutes) : newStep(s.after_minutes))} className={SELECT}>
        <option value="send">tell</option>
        <option value="ticket">open a ticket</option>
      </select>
    </>
  )
}

function WhenAcknowledged({ value: s, onChange }: Part<Step>) {
  return (
    <label className="flex items-center gap-2">
      <input type="checkbox" className="h-4 w-4 accent-brand" checked={s.when_acknowledged} onChange={(e) => onChange({ ...s, when_acknowledged: e.target.checked })} />
      Also when acknowledged
    </label>
  )
}

function Tell({ value: s, onChange, channels, names }: Part<SendStep> & Pick<Props, 'channels' | 'names'>) {
  const groups = useUserGroups()
  const onCall = useOnCall()
  const people = usePeople()
  const set = (part: Partial<SendStep>) => onChange({ ...s, ...part })
  const who = [
    { key: 'everyone', name: 'Everyone' },
    ...(groups.data ?? []).map((g) => ({ key: `group:${g.id}`, name: `${g.name} (group)` })),
    ...(onCall.data?.rotations ?? []).map((r) => ({ key: `on_call:${r.group_id}`, name: `On call: ${r.group}` })),
    ...channels.filter((c) => c.shared).map((c) => ({ key: `channel:${c.id}`, name: `${c.name} (channel)` })),
    ...(people.data ?? []).filter((p) => !p.disabled).map((p) => ({ key: `user:${p.id}`, name: p.display_name || p.username })),
  ]
  const nameOf = (r: Recipient) => (r.kind === 'everyone' ? 'Everyone' : (names[r.kind](r.id) ?? '…'))
  // A channel is told by itself, whatever media people have.
  const persons = s.to.length === 0 || s.to.some((r) => r.kind !== 'channel')
  const repeats = s.repeat_minutes !== null
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <Start value={s} onChange={onChange} />
        <Choose title="People and groups" none="Choose who" picked={s.to.map((r) => ({ key: keyOf(r), name: nameOf(r) }))} onChange={(p) => set({ to: p.map((x) => recipient(x.key)) })} rows={who} error={groups.error} />
        {persons && (
          <>
            via
            <Choose
              title="Media"
              none="all their media"
              picked={s.channel_ids.map((id) => ({ key: String(id), name: channels.find((c) => c.id === id)?.name ?? 'Deleted' }))}
              onChange={(p) => set({ channel_ids: p.map((x) => Number(x.key)) })}
              rows={channels.filter((c) => c.personal).map((c) => ({ key: String(c.id), name: c.name }))}
            />
          </>
        )}
      </div>
      <div className="flex min-h-10 flex-wrap items-center gap-2">
        <label className="flex items-center gap-2">
          <input type="checkbox" className="h-4 w-4 accent-brand" checked={repeats} onChange={(e) => set(e.target.checked ? { repeat_minutes: 30 } : { repeat_minutes: null, repeat_times: null })} />
          Repeat
        </label>
        {repeats && (
          <>
            every
            <input type="number" aria-label="Minutes between repeats" required min={5} max={527_040} value={Number.isNaN(s.repeat_minutes) ? '' : (s.repeat_minutes ?? '')} onChange={(e) => set({ repeat_minutes: e.target.valueAsNumber })} className={NUMBER} />
            min
            <select aria-label="How often" value={s.repeat_times === null ? '' : 'times'} onChange={(e) => set({ repeat_times: e.target.value ? 3 : null })} className={SELECT}>
              <option value="">{s.when_acknowledged ? 'until it is over' : 'until acknowledged'}</option>
              <option value="times">this many times</option>
            </select>
            {s.repeat_times !== null && <input type="number" aria-label="Times" required min={1} max={10_000} value={Number.isNaN(s.repeat_times) ? '' : s.repeat_times} onChange={(e) => set({ repeat_times: e.target.valueAsNumber })} className={NUMBER} />}
          </>
        )}
        <WhenAcknowledged value={s} onChange={onChange} />
      </div>
    </>
  )
}
