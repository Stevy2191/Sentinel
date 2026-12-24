import { useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { Confirm } from '../feedback/Confirm'
import { FormError } from '../feedback/FormError'
import { timeZones } from '../time/zones'
import { Button, Checkbox, Modal, Select, TextInput } from '../ui'
import { DAY_NAMES, DAYS, type Hours, type Special, type TimePeriod } from './time-periods'

const WORK: Hours = { days: ['mon', 'tue', 'wed', 'thu', 'fri'], from: '08:00', to: '17:00' }
const HOLIDAY: Special = { name: '', first: '', last: null, every_year: false, from: null, to: null }
const TIME = 'h-9 rounded-md border border-line bg-bg px-2 text-sm text-fg'

/** Rows people add and take away need keys of their own. */
function useRows<T>(first: T[]) {
  const next = useRef(first.length)
  const [rows, setRows] = useState(() => first.map((value, key) => ({ key, value })))
  return {
    rows,
    values: rows.map((r) => r.value),
    add: (value: T) => setRows([...rows, { key: next.current++, value }]),
    change: (key: number, part: Partial<T>) => setRows(rows.map((r) => (r.key === key ? { key, value: { ...r.value, ...part } } : r))),
    remove: (key: number) => setRows(rows.filter((r) => r.key !== key)),
  }
}

/** A new time period, or changes to one. */
export function PeriodDialog({ period, all, onClose }: { period?: TimePeriod; all: TimePeriod[]; onClose: () => void }) {
  const client = useQueryClient()
  const [name, setName] = useState(period?.name ?? '')
  const [description, setDescription] = useState(period?.description ?? '')
  const [zone, setZone] = useState(period?.time_zone ?? '')
  const [outside, setOutside] = useState(period?.outside_of ? String(period.outside_of) : '')
  // A time box has no 24:00; 00:00 as the end means the same.
  const hours = useRows<Hours>(period ? period.hours.map((h) => (h.to === '24:00' ? { ...h, to: '00:00' } : h)) : [WORK])
  const dates = useRows<Special>(period?.dates ?? [])
  const [deleting, setDeleting] = useState(false)
  const done = async () => {
    await client.invalidateQueries({ queryKey: ['time-periods'] })
    onClose()
  }
  const save = useMutation({
    mutationFn: () => {
      const own = outside === ''
      const body = {
        name,
        description,
        outside_of: own ? null : Number(outside),
        time_zone: own && zone ? zone : null,
        hours: own ? hours.values : [],
        dates: own ? dates.values.map((d) => ({ ...d, last: d.last || null, from: d.from || null, to: d.to || null })) : [],
      }
      return period ? api('PUT', `/time-periods/${period.id}`, body) : api('POST', '/time-periods', body)
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => api('DELETE', `/time-periods/${period?.id}`), onSuccess: done })
  if (deleting)
    return (
      <Confirm title={`Delete ${period?.name}?`} action="Delete time period" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate()} onClose={onClose}>
        This cannot be undone.
      </Confirm>
    )
  const error = (field: string) => fieldError(save.error, field)
  const others = all.filter((p) => p.id !== period?.id && p.built_in !== 'always' && p.outside_of === null)
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={period ? `Edit ${period.name}` : 'New time period'}
      footer={
        <>
          {period && !period.built_in && (
            <Button className="mr-auto" onClick={() => setDeleting(true)}>
              Delete…
            </Button>
          )}
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="time-period" busy={save.isPending}>
            {period ? 'Save' : 'Add time period'}
          </Button>
        </>
      }
    >
      <form
        id="time-period"
        className="space-y-5"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Name" required maxLength={64} value={name} onChange={(e) => setName(e.target.value)} error={error('name')} />
          <TextInput label="What it is for" maxLength={500} value={description} onChange={(e) => setDescription(e.target.value)} error={error('description')} />
          <Select label="When" value={outside} onChange={(e) => setOutside(e.target.value)} options={[{ value: '', label: 'At the hours below' }, ...others.map((p) => ({ value: String(p.id), label: `Every time outside ${p.name}` }))]} error={error('outside_of')} />
          {outside === '' && (
            <Select label="Time zone" value={zone} onChange={(e) => setZone(e.target.value)} options={[{ value: '', label: 'Same as All hosts' }, ...timeZones(zone || undefined).map((z) => ({ value: z, label: z.replaceAll('_', ' ') }))]} error={error('time_zone')} />
          )}
        </div>
        {outside === '' && (
          <>
            <Section title="Hours of the week" add="+ Hours" onAdd={() => hours.add(WORK)} error={error('hours')}>
              {hours.rows.map(({ key, value: h }, i) => (
                <li key={key} aria-label={`Hours ${i + 1}`} className="flex flex-wrap items-center gap-x-4 gap-y-2 py-2.5">
                  <div className="flex flex-wrap gap-x-3 gap-y-1">
                    {DAYS.map((d) => (
                      <label key={d} className="flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          className="h-4 w-4 accent-brand"
                          checked={h.days.includes(d)}
                          onChange={(e) => hours.change(key, { days: e.target.checked ? DAYS.filter((x) => x === d || h.days.includes(x)) : h.days.filter((x) => x !== d) })}
                        />
                        {DAY_NAMES[d]}
                      </label>
                    ))}
                  </div>
                  <span className="flex items-center gap-2">
                    <input type="time" aria-label="From" required value={h.from} onChange={(e) => hours.change(key, { from: e.target.value })} className={TIME} />
                    –
                    <input type="time" aria-label="Until" required value={h.to} onChange={(e) => hours.change(key, { to: e.target.value })} className={TIME} />
                  </span>
                  <Remove label={`Remove hours ${i + 1}`} onClick={() => hours.remove(key)} />
                </li>
              ))}
            </Section>
            <Section title="Special days" hint="No weekly hours on these days. Without hours of their own, the whole day is outside." add="+ Day" onAdd={() => dates.add(HOLIDAY)} error={error('dates')}>
              {dates.rows.map(({ key, value: d }, i) => (
                <li key={key} aria-label={`Special day ${i + 1}`} className="flex flex-wrap items-center gap-2 py-2.5">
                  <input aria-label="Name of the day" placeholder="Holiday" required maxLength={64} value={d.name} onChange={(e) => dates.change(key, { name: e.target.value })} className={`${TIME} w-40`} />
                  <input type="date" aria-label="First day" required value={d.first} onChange={(e) => dates.change(key, { first: e.target.value })} className={TIME} />
                  –
                  <input type="date" aria-label="Last day, if more than one" value={d.last ?? ''} onChange={(e) => dates.change(key, { last: e.target.value })} className={TIME} />
                  <Checkbox label="Every year" className="px-1" checked={d.every_year} onChange={(e) => dates.change(key, { every_year: e.target.checked })} />
                  <span className="flex items-center gap-2">
                    Open
                    <input type="time" aria-label="Open from" value={d.from ?? ''} onChange={(e) => dates.change(key, { from: e.target.value })} className={TIME} />
                    –
                    <input type="time" aria-label="Open until" value={d.to ?? ''} onChange={(e) => dates.change(key, { to: e.target.value })} className={TIME} />
                  </span>
                  <Remove label={`Remove ${d.name || `special day ${i + 1}`}`} onClick={() => dates.remove(key)} />
                </li>
              ))}
            </Section>
          </>
        )}
        <FormError error={save.error} shown={['name', 'description', 'outside_of', 'time_zone', 'hours', 'dates']} />
      </form>
    </Modal>
  )
}

function Section({ title, hint, add, onAdd, error, children }: { title: string; hint?: string; add: string; onAdd: () => void; error?: string; children: React.ReactNode }) {
  return (
    <section>
      <div className="flex items-center gap-3">
        <h3 className="text-sm font-medium">{title}</h3>
        <Button size="sm" className="ml-auto" onClick={onAdd}>
          {add}
        </Button>
      </div>
      {hint && <p className="text-xs text-muted">{hint}</p>}
      <ul className="divide-y divide-line/60 text-sm">{children}</ul>
      {error && (
        <p role="alert" className="mt-1 text-sm text-crit">
          {error}
        </p>
      )}
    </section>
  )
}

function Remove({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" aria-label={label} title="Remove" onClick={onClick} className="ml-auto rounded px-2 py-1 text-muted hover:bg-raised hover:text-fg">
      <span aria-hidden>✕</span>
    </button>
  )
}
