import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router'
import { FileFields } from '../agents/FileFields'
import { FoundBox } from '../agents/FoundBox'
import { toDraft, toParams } from '../agents/files'
import { CopyLine } from '../agents/CopyLine'
import { JobFields } from '../agents/JobFields'
import { jobParams, jobsOf, toJob } from '../agents/jobs'
import { LogFields } from '../agents/LogFields'
import { allowCommand, logParams, toLog } from '../agents/logs'
import { ProgramFields } from '../agents/ProgramFields'
import { programParams, toProgram } from '../agents/programs'
import { ScriptFields } from '../agents/ScriptFields'
import { useServer } from '../agents/server'
import { api, ApiError } from '../api/client'
import { useCrumb } from '../app/crumb'
import { PageHeader } from '../app/PageHeader'
import { nowText, useDecide, useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { helpPath } from '../help/data'
import { useHost, type Host } from '../host/host'
import type { Service } from '../service/service'
import { ServiceDialog } from '../service/ServiceDialog'
import { Button, Card, Select, buttonClass, cx, useToast } from '../ui'

const WHATS = [
  { id: 'file', title: 'File or folder', about: 'Is it there, how old, how big, how many files' },
  { id: 'job', title: 'Scheduled job', about: 'Did it run, and did it work' },
  { id: 'program', title: 'Program', about: 'Does it run, and what does it use' },
  { id: 'service', title: 'Service', about: 'Is it running' },
  { id: 'log', title: 'Log file', about: 'Warn when a line appears' },
  { id: 'script', title: 'Your own script', about: 'Whatever a script on the server says' },
] as const

/** A check of one's own on a server with the agent. */
export function AddCheck() {
  const { id = '' } = useParams()
  const host = useHost(/^\d+$/.test(id) ? Number(id) : 0)
  useCrumb('Add a check', host.data && { label: host.data.name, to: `/hosts/${host.data.id}` })
  if (host.data) return <Page host={host.data} />
  if (host.isError) return <ErrorState error={host.error} what="the host" onRetry={() => void host.refetch()} full />
  return <Loading full />
}

function Page({ host }: { host: Host }) {
  const [params, setParams] = useSearchParams()
  const [other, setOther] = useState<'any' | 'push' | null>(null)
  const at = WHATS.find((w) => w.id === params.get('what'))?.id ?? 'file'
  const item = (on: boolean) => cx('block w-full rounded-xl border px-5 py-3 text-left', on ? 'border-brand bg-brand/15' : 'border-line bg-surface hover:border-brand hover:bg-raised')
  const text = (title: string, about: string) => (
    <>
      <span className="block text-sm font-semibold">{title}</span>
      <span className="block text-xs text-muted">{about}</span>
    </>
  )
  return (
    <div className="grid gap-5">
      <PageHeader title="Add a check" detail={host.name} />
      <div className="grid items-start gap-5 lg:grid-cols-[18rem_minmax(0,1fr)]">
        <ul aria-label="What to check" className="grid gap-3 sm:grid-cols-2 lg:grid-cols-1">
          {WHATS.map((w) => (
            <li key={w.id}>
              <button type="button" aria-pressed={at === w.id} className={item(at === w.id)} onClick={() => setParams({ what: w.id }, { replace: true })}>
                {text(w.title, w.about)}
              </button>
            </li>
          ))}
          <li>
            <button type="button" className={item(false)} onClick={() => setOther('any')}>
              {text('From outside…', 'A website, port, certificate and more, checked by Sentinel itself')}
            </button>
          </li>
        </ul>
        {at === 'file' ? <FileForm host={host} /> : at === 'job' ? <JobForm host={host} onPush={() => setOther('push')} /> : at === 'program' ? <ProgramForm host={host} /> : at === 'log' ? <LogForm host={host} /> : at === 'script' ? <ScriptForm host={host} /> : <ServiceForm host={host} />}
      </div>
      {other && <ServiceDialog host={host.id} kind={other === 'push' ? 'push' : undefined} onClose={() => setOther(null)} />}
    </div>
  )
}

function Buttons({ host, busy, disabled, note }: { host: number; busy: boolean; disabled?: boolean; note?: string }) {
  return (
    <div className="flex flex-wrap items-center gap-3">
      {note && <p className="flex-1 basis-72 text-sm text-muted">{note}</p>}
      <div className="ml-auto flex gap-2">
        <Link to={`/hosts/${host}?tab=services`} className={buttonClass()}>
          Cancel
        </Link>
        <Button variant="primary" type="submit" busy={busy} disabled={disabled}>
          Add check
        </Button>
      </div>
    </div>
  )
}

/** Back to the server's checks, where the new one is. */
function useAdded(host: number) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  return async (name: string, more = 0) => {
    await client.invalidateQueries()
    toast.push({ kind: 'success', title: more ? `${name} and ${more} more were added` : `${name} was added`, detail: 'The first result is here within about a minute.' })
    void navigate(`/hosts/${host}?tab=services`)
  }
}

function FileForm({ host }: { host: Host }) {
  const added = useAdded(host.id)
  const [name, setName] = useState('')
  const [draft, setDraft] = useState(() => toDraft())
  const save = useMutation({
    mutationFn: () => api<Service>('POST', `/hosts/${host.id}/services`, { name: name.trim(), kind: 'agent', params: toParams(draft) }),
    onSuccess: (made) => added(made.name),
  })
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <Card title="File or folder">
        <FileFields host={host.name} name={name} onName={setName} draft={draft} onChange={setDraft} error={save.error} taken={taken} />
      </Card>
      <FoundBox host={host.id} path={draft.path} />
      {!taken && <FormError error={save.error} shown={save.error instanceof ApiError ? Object.keys(save.error.fields) : []} />}
      <Buttons host={host.id} busy={save.isPending} note="Sentinel sees names, sizes and times. It never reads what is in the files." />
    </form>
  )
}

function ProgramForm({ host }: { host: Host }) {
  const added = useAdded(host.id)
  const [name, setName] = useState('')
  const [draft, setDraft] = useState(() => toProgram())
  const save = useMutation({
    mutationFn: () => api<Service>('POST', `/hosts/${host.id}/services`, { name: name.trim(), kind: 'agent', params: programParams(draft) }),
    onSuccess: (made) => added(made.name),
  })
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <Card title="Program">
        <ProgramFields host={host} name={name} onName={setName} draft={draft} onChange={setDraft} error={save.error} taken={taken} />
      </Card>
      {!taken && <FormError error={save.error} shown={save.error instanceof ApiError ? Object.keys(save.error.fields) : []} />}
      <Buttons host={host.id} busy={save.isPending} note="Sentinel sees the names of programs and what they use. It never reads their command lines." />
    </form>
  )
}

function LogForm({ host }: { host: Host }) {
  const added = useAdded(host.id)
  const [name, setName] = useState('')
  const [draft, setDraft] = useState(() => toLog())
  const save = useMutation({
    mutationFn: () => api<Service>('POST', `/hosts/${host.id}/services`, { name: name.trim(), kind: 'agent', params: logParams(draft) }),
    onSuccess: (made) => added(made.name),
  })
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <Card title="Log file">
        <LogFields host={host.name} name={name} onName={setName} draft={draft} onChange={setDraft} error={save.error} taken={taken} />
      </Card>
      <section aria-label="Allow it on the server" className="grid gap-3 rounded-xl border border-line bg-surface px-5 py-4 text-sm">
        <p>
          <strong className="font-semibold">Once for each folder:</strong> say on the server itself that the agent may read logs there. The command tells you what else to do.{' '}
          <Link to={helpPath('log-files')} className="text-brand hover:underline">
            Why, and how
          </Link>
        </p>
        <CopyLine text={allowCommand(draft.path)} />
      </section>
      {!taken && <FormError error={save.error} shown={save.error instanceof ApiError ? Object.keys(save.error.fields) : []} />}
      <Buttons host={host.id} busy={save.isPending} note="The agent sends the line that it finds and up to two lines before and after it. Whoever can see this server in Sentinel can read them, and they are in alerts." />
    </form>
  )
}

function JobForm({ host, onPush }: { host: Host; onPush: () => void }) {
  const added = useAdded(host.id)
  const values = useDeviceValues(host.id)
  const jobs = jobsOf(values.data ?? [])
  const [name, setName] = useState('')
  const [draft, setDraft] = useState(() => toJob())
  const save = useMutation({
    mutationFn: () => api<Service>('POST', `/hosts/${host.id}/services`, { name: name.trim(), kind: 'agent', params: jobParams(draft) }),
    onSuccess: (made) => added(made.name),
  })
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  if (values.error && !values.data) return <ErrorState error={values.error} what="its jobs" onRetry={() => void values.refetch()} />
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <Card title="Scheduled job">
        {values.data && jobs.length === 0 ? (
          <p className="text-sm">The agent sees no jobs here. It lists the timers of systemd on Linux; an agent from before this check needs an update first.</p>
        ) : (
          <JobFields host={host.name} jobs={jobs} name={name} onName={setName} draft={draft} onChange={setDraft} error={save.error} taken={taken} />
        )}
      </Card>
      <section aria-label="Other jobs" className="flex flex-wrap items-center gap-x-4 gap-y-3 rounded-xl border border-line bg-surface px-5 py-4 text-sm">
        <p className="min-w-0 flex-1 basis-72">
          <strong className="font-semibold">Cron, or a scheduled task of Windows?</strong> Those do not tell the agent how a run went. Let the job itself tell Sentinel: you get an address that it calls when it is done.
        </p>
        <Button onClick={onPush}>Get an address</Button>
      </section>
      {!taken && <FormError error={save.error} shown={save.error instanceof ApiError ? Object.keys(save.error.fields) : []} />}
      <Buttons host={host.id} busy={save.isPending} disabled={jobs.length === 0} />
    </form>
  )
}

function ScriptForm({ host }: { host: Host }) {
  const added = useAdded(host.id)
  const server = useServer(host.id, true)
  const offers = useOffers(host.id)
  const values = useDeviceValues(host.id)
  const decide = useDecide(host.id)
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set())
  const free = (offers.data?.offers ?? []).filter((o) => o.kind === 'agent' && o.metric === 'script_check' && ['new', 'available', 'ignored'].includes(o.status)).sort((a, b) => a.name.localeCompare(b.name))
  const watch = free.filter((o) => picked.has(o.instance))
  const pick = (name: string, on: boolean) => setPicked((old) => new Set(on ? [...old, name] : [...old].filter((n) => n !== name)))
  const error = offers.error ?? values.error
  if (error && !(offers.data && values.data)) return <ErrorState error={error} what="its scripts" onRetry={() => void Promise.all([offers.refetch(), values.refetch()])} />
  if (!offers.data || !values.data) return <Loading />
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        const [first, ...more] = watch
        if (first) decide.mutate({ watch }, { onSuccess: () => added(first.name, more.length) })
      }}
    >
      <Card title="Your own script">
        <ScriptFields host={host.name} windows={server.data?.os === 'windows'} offers={free} values={values.data} picked={picked} onPick={pick} />
      </Card>
      <FormError error={decide.error} />
      <Buttons host={host.id} busy={decide.isPending} disabled={watch.length === 0} note="Sentinel cannot put a script on a server or change one. Only an administrator of the server can." />
    </form>
  )
}

function ServiceForm({ host }: { host: Host }) {
  const added = useAdded(host.id)
  const offers = useOffers(host.id)
  const values = useDeviceValues(host.id).data
  const decide = useDecide(host.id)
  const [picked, setPicked] = useState('')
  const free = (offers.data?.offers ?? []).filter((o) => o.kind === 'agent' && o.metric === 'service_state' && ['new', 'available', 'ignored'].includes(o.status)).sort((a, b) => a.instance.localeCompare(b.instance))
  const offer = free.find((o) => o.instance === picked)
  const now = offer && values?.find((v) => v.metric === offer.metric && v.instance === offer.instance)
  if (offers.error && !offers.data) return <ErrorState error={offers.error} what="its services" onRetry={() => void offers.refetch()} />
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        if (offer) decide.mutate({ watch: [offer] }, { onSuccess: () => added(offer.name) })
      }}
    >
      <Card title="Service">
        <div className="space-y-4">
          <Select
            label={`Service on ${host.name}`}
            required
            value={picked}
            onChange={(e) => setPicked(e.target.value)}
            options={[{ value: '', label: offers.data && free.length === 0 ? 'Each one has a check already' : 'Choose one' }, ...free.map((o) => ({ value: o.instance, label: o.instance }))]}
          />
          {now && <p className="text-sm">Now: {nowText(now)}</p>}
          <p className="text-sm text-muted">Critical when it stops or fails. The check “Services” already warns about every service that should run and does not; one of its own tells you with more weight.</p>
        </div>
      </Card>
      <FormError error={decide.error} />
      <Buttons host={host.id} busy={decide.isPending} disabled={!offer} />
    </form>
  )
}
