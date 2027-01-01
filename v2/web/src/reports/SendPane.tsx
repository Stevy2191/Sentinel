import { useState } from 'react'
import { Choose } from '../alerts/Choose'
import { DAY_NAMES, DAYS } from '../settings/time-periods'
import { Time } from '../time/Time'
import { timeZones } from '../time/zones'
import { Button, Checkbox, Select, TextInput } from '../ui'
import { useRecipients } from './api'
import { EVERY, nth } from './periods'
import type { Schedule, Setup } from './types'

interface SendPaneProps {
  setup: Setup
  onChange: (to: Partial<Setup>) => void
  error: (field: string) => string | undefined
  /** When it is made next, as the server says. */
  next?: string | null
  /** What went wrong the last time. */
  problem?: string | null
}

/** When a report is made by itself, and who gets it. */
export function SendPane({ setup: s, onChange, error, next, problem }: SendPaneProps) {
  const people = useRecipients()
  const [email, setEmail] = useState('')
  const at = s.schedule
  const set = (to: Partial<Schedule>) => onChange({ schedule: { ...at, ...to } })
  const rows = people.data?.map((p) => ({ key: String(p.id), name: p.name, id: p.id }))
  const add = () => {
    const now = email.trim()
    if (now && !s.emails.includes(now)) onChange({ emails: [...s.emails, now] })
    setEmail('')
  }
  return (
    <div className="space-y-5">
      {problem && (
        <p className="break-words rounded-md bg-raised px-3 py-2 text-sm">
          <span className="font-medium">The last one did not go out.</span> {problem}
        </p>
      )}
      <Checkbox label="Make it on a schedule" checked={at.on} onChange={(e) => set({ on: e.target.checked })} />
      {at.on && (
        <div className="space-y-3">
          <div className="grid grid-cols-2 gap-3">
            <Select label="How often" value={at.every} onChange={(e) => set({ every: e.target.value as Schedule['every'] })} options={EVERY} />
            {at.every === 'week' && <Select label="On" value={at.weekday} onChange={(e) => set({ weekday: e.target.value })} options={DAYS.map((d) => ({ value: d, label: DAY_NAMES[d] }))} />}
            {(at.every === 'month' || at.every === 'quarter') && <Select label="On the" value={String(at.day)} onChange={(e) => set({ day: Number(e.target.value) })} options={Array.from({ length: 28 }, (_, n) => ({ value: String(n + 1), label: nth(n + 1) }))} />}
            <TextInput label="At" type="time" required value={at.time} onChange={(e) => set({ time: e.target.value })} error={error('time')} />
            <div className={at.every === 'day' ? 'col-span-2' : undefined}>
              <Select label="Time zone" value={at.zone} onChange={(e) => set({ zone: e.target.value })} options={timeZones(at.zone).map((z) => ({ value: z, label: z.replaceAll('_', ' ') }))} error={error('zone')} />
            </div>
          </div>
          {next && (
            <p className="text-sm text-muted">
              Next: <Time at={next} />
            </p>
          )}
        </div>
      )}
      <fieldset className="space-y-3">
        <legend className="mb-2 text-sm font-medium">Goes to</legend>
        <Choose title="People" none="Choose people" picked={rows?.filter((p) => s.users.includes(p.id)) ?? []} rows={rows} error={people.error} onChange={(p) => onChange({ users: p.map((x) => x.id) })} />
        {s.emails.length > 0 && (
          <ul aria-label="Other addresses" className="flex flex-wrap gap-2 text-sm">
            {s.emails.map((e) => (
              <li key={e} className="flex max-w-full items-center gap-1 rounded-md bg-nav-active py-1 pl-3 pr-1">
                <span className="min-w-0 break-words">{e}</span>
                <button type="button" aria-label={`Remove ${e}`} onClick={() => onChange({ emails: s.emails.filter((x) => x !== e) })} className="rounded px-1.5 hover:bg-raised">
                  <span aria-hidden>✕</span>
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="flex items-end gap-2">
          <div className="min-w-0 flex-1">
            <TextInput label="Another email address" type="email" value={email} onChange={(e) => setEmail(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), add())} error={error('emails')} />
          </div>
          <Button onClick={add} disabled={!email.trim()}>
            Add
          </Button>
        </div>
      </fieldset>
      <fieldset className="space-y-2">
        <legend className="mb-2 text-sm font-medium">Attached as</legend>
        {(['pdf', 'docx'] as const).map((f) => (
          <Checkbox key={f} label={f === 'pdf' ? 'PDF' : 'Word'} checked={s.formats.includes(f)} onChange={(e) => onChange({ formats: e.target.checked ? [...s.formats, f] : s.formats.filter((x) => x !== f) })} />
        ))}
      </fieldset>
      <Checkbox label="Let me finish it first" help="It waits as a draft for your summary, and goes out when you make it final." checked={s.review} onChange={(e) => onChange({ review: e.target.checked })} />
    </div>
  )
}
