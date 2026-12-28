import { useState, type FormEvent } from 'react'
import { ApiError } from '../api/client'
import { FormError } from '../feedback/FormError'
import { signInFor, signInOptions, SHARED, useOwnCredentials } from '../own-credentials/own'
import { Button, Select, TextInput } from '../ui'
import { fromDevice, MOST_FROM_DEVICE, placeName, RECORDS, usePlaces, type From, type Options, type Tool } from './tools'

const ABOUT: Record<Tool, { title: string; detail: string; target: string; hint: string }> = {
  ping: { title: 'Ping', detail: 'Does it answer, how fast, and does anything get lost?', target: 'Host', hint: 'Host, address or DNS name' },
  mtr: { title: 'MTR', detail: 'Every step on the way, asked again and again: shows where packets get lost', target: 'Host', hint: 'Host, address or DNS name' },
  traceroute: { title: 'Traceroute', detail: 'The routers on the way', target: 'Host', hint: 'Host, address or DNS name' },
  dns: { title: 'DNS lookup', detail: 'What DNS says now, past every cache of Sentinel', target: 'Name', hint: 'www.example.org, or an address for PTR' },
  ports: { title: 'Port check', detail: 'Which TCP ports accept connections', target: 'Host', hint: 'Host, address or DNS name' },
  certificate: { title: 'Certificate', detail: 'What a TLS server shows, and whether it can be trusted', target: 'Host', hint: 'www.example.org' },
}

/** The fields as they are typed. */
type Typed = Record<'count' | 'every' | 'size' | 'with' | 'record' | 'server' | 'ports' | 'port', string>

const typedOf = (tool: Tool, o: Options): Typed => ({
  count: String(o.count ?? (tool === 'mtr' ? 20 : 10)),
  every: String((o.every_ms ?? 1000) / 1000),
  size: String(o.size ?? 56),
  with: o.with ?? 'icmp',
  record: o.record ?? 'A',
  server: o.server ?? '',
  ports: o.ports ?? 'common',
  port: String(o.port ?? 443),
})

const optionsOf = (tool: Tool, t: Typed): Options => {
  const times = { count: Number(t.count), every_ms: Math.round(Number(t.every) * 1000) }
  const kind = { with: t.with === 'udp' ? ('udp' as const) : ('icmp' as const) }
  switch (tool) {
    case 'ping':
      return { ...times, size: Number(t.size) }
    case 'mtr':
      return { ...times, ...kind }
    case 'traceroute':
      return kind
    case 'dns':
      return { record: t.record, ...(t.server.trim() && { server: t.server.trim() }) }
    case 'ports':
      return { ports: t.ports }
    case 'certificate':
      return { port: Number(t.port) }
  }
}

const EVERY = ['0.2', '0.5', '1', '2', '5'].map((value) => ({ value, label: value === '1' ? 'Every second' : `Every ${value} seconds` }))
const WITH = [
  { value: 'icmp', label: 'Pings (ICMP)' },
  { value: 'udp', label: 'UDP' },
]

/** What to ask, how, and from where. */
export function ToolForm({ tool, target, options, from, signIn, before, onSignIn, busy, error, onRun, onTarget }: { tool: Tool; target: string; options: Options; from: From | undefined; signIn: string; /** The run in the form used one of your own. */ before: boolean; onSignIn: (to: string) => void; busy: boolean; error: Error | null; onRun: (target: string, options: Options, from?: From) => void; onTarget: (target: string) => void }) {
  const [typed, setTyped] = useState(() => typedOf(tool, options))
  const [host, setHost] = useState(String(from?.host ?? ''))
  const [address, setAddress] = useState(from?.address ?? '')
  const places = usePlaces(tool).data ?? []
  const place = fromDevice(tool) ? places.find((p) => String(p.host.id) === host) : undefined
  const own = useOwnCredentials().data ?? []
  const ownId = place && signInFor(signIn, own, place.shared, before)
  const about = ABOUT[tool]
  const fields = error instanceof ApiError ? error.fields : {}
  const set = (key: keyof Typed) => (e: { target: { value: string } }) => setTyped({ ...typed, [key]: e.target.value })
  const run = (e: FormEvent) => {
    e.preventDefault()
    if (!place) return onRun(target.trim(), optionsOf(tool, typed))
    // The device decides about the rest.
    onRun(target.trim(), tool === 'ping' ? { count: Number(typed.count) } : {}, { host: place.host.id, ...(address && { address }), ...(ownId && { own_credential: ownId }) })
  }
  const count = <TextInput label={tool === 'ping' ? 'Pings' : 'Rounds'} type="number" required min={1} max={place ? MOST_FROM_DEVICE : 100} value={typed.count} onChange={set('count')} error={fields.count} />
  const every = <Select label="How often" options={EVERY} value={typed.every} onChange={set('every')} error={fields.every_ms} />
  const kind = <Select label="With" options={WITH} value={typed.with} onChange={set('with')} />
  return (
    <section aria-label={about.title} className="rounded-xl border border-line bg-surface p-5">
      <div className="mb-3 flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h2 className="font-semibold">{about.title}</h2>
        <p className="text-sm text-muted">{about.detail}</p>
      </div>
      {Object.keys(fields).length === 0 && <FormError error={error} />}
      <form onSubmit={run} className="flex flex-wrap items-start gap-3">
        <div className="min-w-0 flex-[2_1_11rem]">
          <TextInput label={about.target} required autoFocus autoComplete="off" spellCheck={false} maxLength={253} placeholder={about.hint} value={target} onChange={(e) => onTarget(e.target.value)} error={fields.target} />
        </div>
        {fromDevice(tool) && places.length > 0 && (
          <div className="min-w-0 flex-[1_1_10rem]">
            <Select
              label="From"
              options={[{ value: '', label: 'Sentinel server' }, ...places.map((p) => ({ value: String(p.host.id), label: p.host.name }))]}
              value={place ? host : ''}
              onChange={(e) => {
                setHost(e.target.value)
                setAddress('')
              }}
              error={fields.from}
            />
          </div>
        )}
        {place && place.addresses.length > 0 && (
          <div className="min-w-0 flex-[2_1_14rem]">
            <Select label="VLAN or port" options={[{ value: '', label: 'The device chooses' }, ...place.addresses.map((a) => ({ value: a.address, label: placeName(a) }))]} value={address} onChange={(e) => setAddress(e.target.value)} />
          </div>
        )}
        {place && own.length > 0 && (
          <div className="min-w-0 flex-[1_1_12rem]">
            <Select label="Sign in as" options={signInOptions(own, place.shared)} value={ownId ? String(ownId) : SHARED} onChange={(e) => onSignIn(e.target.value)} />
          </div>
        )}
        {(tool === 'ping' || tool === 'mtr') && (
          <>
            <div className="w-24">{count}</div>
            {!place && <div className="w-44">{every}</div>}
          </>
        )}
        {tool === 'ping' && !place && (
          <div className="w-24">
            <TextInput label="Bytes" type="number" required min={0} max={1472} value={typed.size} onChange={set('size')} error={fields.size} />
          </div>
        )}
        {(tool === 'mtr' || tool === 'traceroute') && !place && <div className="w-40">{kind}</div>}
        {tool === 'dns' && (
          <>
            <div className="w-28">
              <Select label="Record" options={RECORDS.map((r) => ({ value: r, label: r }))} value={typed.record} onChange={set('record')} error={fields.record} />
            </div>
            <div className="min-w-0 flex-[2_1_12rem]">
              <TextInput label="Ask this server" autoComplete="off" spellCheck={false} placeholder="The one of this server" value={typed.server} onChange={set('server')} error={fields.server} />
            </div>
          </>
        )}
        {tool === 'ports' && (
          <div className="min-w-0 flex-[2_1_14rem]">
            <TextInput label="Ports" required autoComplete="off" spellCheck={false} placeholder="22, 80, 8000-8010" help="“common” asks the 53 that say most about a device" value={typed.ports} onChange={set('ports')} error={fields.ports} />
          </div>
        )}
        {tool === 'certificate' && (
          <div className="w-28">
            <TextInput label="Port" type="number" required min={1} max={65535} value={typed.port} onChange={set('port')} error={fields.port} />
          </div>
        )}
        <Button type="submit" variant="primary" busy={busy} className="mt-[26px] h-10">
          Run
        </Button>
      </form>
    </section>
  )
}
