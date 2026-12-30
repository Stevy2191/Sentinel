import { useId, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { DOWNTIME_LINE } from '../feedback/fun'
import { useFun } from '../prefs/prefs'
import { DAY_NAMES, DAYS, type Day } from '../settings/time-periods'
import { useTimeZone } from '../time/useTimeZone'
import { fromZoned, toZoned } from '../time/zoned'
import { timeZones } from '../time/zones'
import { Button, Card, Modal, Select, TextInput, useToast } from '../ui'
import { fromView, type Downtime, type Target } from './downtime'
import { WEEKS, type Repeats, type Series } from './series'
import { Targets } from './Targets'

interface DowntimeFormProps {
  /** The one to change; a new one when left out. */
  of?: Downtime
  /** Or the recurring one. */
  series?: Series
  /** What a new one starts with. */
  targets?: Target[]
  onClose: () => void
  /** Beside the list rather than over the page. */
  card?: boolean
}

const REPEATS: Array<{ value: Repeats | ''; label: string }> = [
  { value: '', label: 'Does not repeat' },
  { value: 'daily', label: 'Daily' },
  { value: 'weekly', label: 'Weekly' },
  { value: 'monthly', label: 'Monthly' },
]
const ONE = ['reason', 'targets', 'starts_at', 'ends_at']
const MANY = ['reason', 'targets', 'from', 'to', 'days', 'week', 'time_zone', 'first_day', 'last_day']

/** Plans a downtime, once or again and again, or changes one that is not
 * over. */
export function DowntimeForm({ of, series, targets: given = [], onClose, card }: DowntimeFormProps) {
  const own = useTimeZone()
  const client = useQueryClient()
  const toast = useToast()
  const fun = useFun()
  const id = useId()
  const begun = of?.state === 'active'
  const old = of ?? series
  const [reason, setReason] = useState(old?.reason ?? '')
  const [targets, setTargets] = useState<Target[]>(() => old?.targets.flatMap(fromView) ?? given)
  const [starts, setStarts] = useState(() => toZoned(of?.starts_at ?? new Date().toISOString(), own))
  const [ends, setEnds] = useState(() => toZoned(of?.ends_at ?? new Date(Date.now() + 2 * 3_600_000).toISOString(), own))
  const [repeats, setRepeats] = useState<Repeats | ''>(series?.repeats ?? '')
  const [from, setFrom] = useState(series?.from ?? '22:00')
  // A time box has no 24:00; 00:00 as the end means the same.
  const [to, setTo] = useState(series ? series.to.replace('24:00', '00:00') : '02:00')
  const [days, setDays] = useState<Day[]>(series?.repeats === 'weekly' ? series.days : ['sat'])
  const [day, setDay] = useState<Day>((series?.repeats === 'monthly' && series.days[0]) || 'tue')
  const [week, setWeek] = useState(series?.week ?? 2)
  const [zone, setZone] = useState(series?.time_zone ?? own)
  const [first, setFirst] = useState(series?.first_day ?? '')
  const [last, setLast] = useState(series?.last_day ?? '')
  const save = useMutation({
    mutationFn: async () => {
      const what = { reason, targets: targets.map((t) => t.input) }
      if (repeats !== '') {
        const body = {
          ...what,
          repeats,
          days: repeats === 'weekly' ? days : repeats === 'monthly' ? [day] : [],
          week: repeats === 'monthly' ? week : null,
          from,
          to,
          time_zone: zone,
          first_day: first || null,
          last_day: last || null,
        }
        await (series ? api('PUT', `/downtimes/series/${series.id}`, body) : api('POST', '/downtimes/series', body))
        return series ? 'Downtime changed' : 'Downtime planned'
      }
      const body = { ...what, ends_at: fromZoned(ends, own) ?? '', ...(!begun && { starts_at: fromZoned(starts, own) ?? '' }) }
      if (of) {
        await api('PATCH', `/downtimes/${of.id}`, body)
        return 'Downtime changed'
      }
      const d = await api<Downtime>('POST', '/downtimes', body)
      return d.state === 'active' ? 'Downtime has begun' : 'Downtime planned'
    },
    onSuccess: async (title) => {
      toast.push({ kind: 'success', title, detail: fun && !of && !series ? DOWNTIME_LINE : undefined })
      await client.invalidateQueries()
      onClose()
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const title = series ? 'Change recurring downtime' : of ? 'Change downtime' : 'Schedule downtime'
  const form = (
    <form
      id={id}
      className="space-y-4"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <TextInput label="Reason" required maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} error={error('reason')} />
      <div>
        <Targets value={targets} onChange={setTargets} />
        <Wrong text={error('targets')} />
      </div>
      {repeats === '' ? (
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Start" type="datetime-local" required disabled={begun} value={starts} onChange={(e) => setStarts(e.target.value)} error={error('starts_at')} />
          <TextInput label="End" type="datetime-local" required value={ends} onChange={(e) => setEnds(e.target.value)} help={`In ${own} time.`} error={error('ends_at')} />
        </div>
      ) : (
        <div className="grid grid-cols-2 gap-4">
          <TextInput label="Start" type="time" required value={from} onChange={(e) => setFrom(e.target.value)} error={error('from')} />
          <TextInput label="End" type="time" required value={to} onChange={(e) => setTo(e.target.value)} help={to <= from ? 'The next day.' : undefined} error={error('to')} />
        </div>
      )}
      {!of && <Select label="Repeat" value={repeats} onChange={(e) => setRepeats(e.target.value as Repeats | '')} options={series ? REPEATS.slice(1) : REPEATS} />}
      {repeats === 'weekly' && (
        <fieldset>
          <legend className="mb-1.5 text-sm font-medium">On</legend>
          <div className="flex flex-wrap gap-x-4 gap-y-1.5 text-sm">
            {DAYS.map((d) => (
              <label key={d} className="flex items-center gap-1.5">
                <input type="checkbox" className="h-4 w-4 accent-brand" checked={days.includes(d)} onChange={(e) => setDays(e.target.checked ? DAYS.filter((x) => x === d || days.includes(x)) : days.filter((x) => x !== d))} />
                {DAY_NAMES[d]}
              </label>
            ))}
          </div>
          <Wrong text={error('days')} />
        </fieldset>
      )}
      {repeats === 'monthly' && (
        <div className="grid grid-cols-2 gap-4">
          <Select label="Week" value={String(week)} onChange={(e) => setWeek(Number(e.target.value))} options={WEEKS.map(([value, label]) => ({ value: String(value), label }))} error={error('week')} />
          <Select label="Day" value={day} onChange={(e) => setDay(e.target.value as Day)} options={DAYS.map((d) => ({ value: d, label: DAY_NAMES[d] }))} error={error('days')} />
        </div>
      )}
      {repeats !== '' && (
        <>
          <Select label="Time zone" value={zone} onChange={(e) => setZone(e.target.value)} options={timeZones(zone).map((z) => ({ value: z, label: z.replaceAll('_', ' ') }))} error={error('time_zone')} />
          <div className="grid grid-cols-2 gap-4">
            <TextInput label="First day" type="date" value={first} onChange={(e) => setFirst(e.target.value)} help={first ? undefined : 'Today when empty.'} error={error('first_day')} />
            <TextInput label="Last day" type="date" value={last} onChange={(e) => setLast(e.target.value)} help={last ? undefined : 'Goes on when empty.'} error={error('last_day')} />
          </div>
        </>
      )}
      <FormError error={save.error} shown={repeats === '' ? ONE : MANY} />
    </form>
  )
  const buttons = (
    <>
      <Button onClick={onClose}>Cancel</Button>
      <Button variant="primary" type="submit" form={id} busy={save.isPending} disabled={targets.length === 0} title={targets.length === 0 ? 'Choose what it applies to' : undefined}>
        Save
      </Button>
    </>
  )
  if (!card)
    return (
      <Modal open onClose={onClose} title={title} footer={buttons}>
        {form}
      </Modal>
    )
  return (
    <Card title={title} className="max-h-full overflow-y-auto">
      {form}
      <div className="mt-5 flex justify-end gap-2">{buttons}</div>
    </Card>
  )
}

function Wrong({ text }: { text?: string }) {
  return (
    text && (
      <p role="alert" className="mt-1 text-sm text-crit">
        {text}
      </p>
    )
  )
}
