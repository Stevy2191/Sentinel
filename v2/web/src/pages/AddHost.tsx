import { useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { AddSeveralDialog } from '../add/AddSeveralDialog'
import { AddTabs } from '../add/AddTabs'
import { errorOf, titleOf, toService, withCheck, type Pick } from '../add/picks'
import { PickRow } from '../add/PickRow'
import { HYPERVISOR, MEDIA, SERVER, WHATS, fitting, mainOf, proposedName, targetOf, type What } from '../add/whats'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { DetectPanel } from '../devices/DetectPanel'
import { OfferList } from '../devices/OfferList'
import { offerKey, recommended, toCheck, type Detected } from '../devices/devices'
import { useDetect } from '../devices/use-detect'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { FolderPicker } from '../folders/FolderPicker'
import { AroundTable } from '../host/AroundTable'
import { NO_CHOICE, candidates, connections, putBehind, toSend, type Around } from '../host/around'
import { useHost, type CheckMode, type Host } from '../host/host'
import { hostKind, isDevice, readsSnmp } from '../host/host-kinds'
import { useFolders, useTagGroups } from '../inventory/queries'
import { KINDS, kindDef } from '../service/kinds'
import { PushUrlsDialog } from '../service/PushUrlsDialog'
import { ServiceFields } from '../service/ServiceFields'
import type { Service } from '../service/service'
import { AddHypervisor } from './AddHypervisor'
import { AddMedia } from './AddMedia'
import { AddServer } from './AddServer'
import { Button, Card, Popover, Select, TextInput, buttonClass, cx, useToast } from '../ui'

type Made = Host & { services: Service[] }

/** First what to monitor, then a form for just that. */
export function AddHost() {
  const [params] = useSearchParams()
  const on = Number(params.get('host'))
  if (params.get('what') === SERVER.id) return on ? <AgentFor id={on} /> : <AddServer back={hrefOf(params)} />
  if (params.get('what') === MEDIA.id) return <AddMedia back={hrefOf(params)} />
  if (params.get('what') === HYPERVISOR.id) return <AddHypervisor back={hrefOf(params)} />
  const what = WHATS.find((w) => w.id === params.get('what'))
  return what ? <AddForm key={what.id} what={what} /> : <Choose />
}

/** The agent for a host that is there already. */
function AgentFor({ id }: { id: number }) {
  const host = useHost(id)
  if (host.error) return <ErrorState error={host.error} what="the host" onRetry={() => void host.refetch()} />
  return host.data ? <AddServer on={host.data} back={`/hosts/${id}`} /> : <Loading full />
}

/** This page with another answer (or none yet), in the same folder. */
function hrefOf(params: URLSearchParams, what?: { id: string }): string {
  const next = new URLSearchParams(params)
  if (what) next.set('what', what.id)
  else next.delete('what')
  return `/config/hosts/new${next.size ? `?${next}` : ''}`
}

/** The list on a host's page it was opened from. */
const backOf = (params: URLSearchParams) => (/^\/(hosts\/\d+\?tab=[a-z]+(&show=all)?|tools\/find\?[\w=&%.+-]+)$/.test(params.get('back') ?? '') ? params.get('back') : null)

function Choose() {
  const me = useMe()
  const [params] = useSearchParams()
  return (
    <div className="grid gap-5">
      <PageHeader title="Add host" detail="A host is anything Sentinel watches." />
      <AddTabs at="one" />
      <Card title="What do you want to monitor?">
        <ul aria-label="What to monitor" className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {[SERVER, HYPERVISOR, MEDIA, ...WHATS].map((w) => (
            <li key={w.id}>
              <Link to={hrefOf(params, w)} className="block h-full rounded-lg border border-line px-4 py-3 hover:border-brand hover:bg-raised">
                <span className="block font-medium">{w.title}</span>
                <span className="mt-1 block text-sm text-muted">{w.about}</span>
              </Link>
            </li>
          ))}
        </ul>
      </Card>
      <p className="text-sm text-muted">
        Is it on something Sentinel already watches? Open that under{' '}
        <Link to="/hosts" className="text-brand hover:underline">
          Hosts
        </Link>{' '}
        and add a service there. To copy a host, open it and choose More, then Clone.
      </p>
      {can(me, 'settings.manage') && (
        <p className="text-sm text-muted">
          Coming from Nagios?{' '}
          <Link to="/config/nagios" className="text-brand hover:underline">
            Import its hosts and checks
          </Link>
          .
        </p>
      )}
    </div>
  )
}

function AddForm({ what }: { what: What }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const [params] = useSearchParams()
  const folders = useFolders()
  const groups = useTagGroups()
  const form = useRef<HTMLFormElement>(null)
  const [target, setTarget] = useState(params.get('address') ?? '')
  const [name, setName] = useState<string | null>(params.get('name'))
  const [mode, setMode] = useState<CheckMode>(what.main ? 'none' : 'icmp')
  const [port, setPort] = useState('')
  const [main, setMain] = useState(what.main)
  const [picks, setPicks] = useState(what.picks)
  const [folder, setFolder] = useState(params.get('folder') ?? '')
  const [tags, setTags] = useState<Record<number, string>>({})
  const card = useRef<HTMLDivElement>(null)
  const [choice, setChoice] = useState(NO_CHOICE)
  const [asking, setAsking] = useState(false)
  const [more, setMore] = useState<{ host: Made; again: boolean } | null>(null)
  const [made, setMade] = useState<{ host: Made; again: boolean } | null>(null)
  const [saved, setSaved] = useState(false)
  const back = backOf(params)
  // What it said over SNMP, and what to watch of that. A camera or a server
  // may not speak it, so for those it is there to use and nothing waits for it.
  const snmp = isDevice(what.id)
  const expected = readsSnmp(what.id)
  const [found, setFound] = useState<Detected | null>(null)
  const [chosen, setChosen] = useState<Set<string>>(new Set())
  const onFound = (d: Detected | null) => {
    setFound(d)
    setChosen(d ? recommended(d.offers) : new Set())
    setChoice(NO_CHOICE)
  }

  const { address, dns_name } = targetOf(what, target)
  const folderId = folder ? Number(folder) : folders.data?.[0]?.id
  const shownName = name ?? (proposedName(what, target) || (found?.suggested_name ?? ''))
  const filled = main && mainOf(what, main, target)
  const mainDef = main && kindDef(main.kind)
  const offered = fitting(what, picks, target)
  // The main check goes first: refusals name a check by its place.
  const going = [...(filled ? [filled] : []), ...offered.filter((p) => p.on)]
  const read = found?.offers.filter((o) => chosen.has(offerKey(o.params))) ?? []
  const count = going.length + read.length
  const change = (id: string, part: Partial<Pick>) => setPicks((all) => all.map((p) => (p.id === id ? { ...p, ...part } : p)))

  const detect = useDetect({ address: address ?? dns_name ?? '', folder: folderId, found, onFound, enabled: snmp })
  // Nobody has looked yet, so saving looks first. No answer: they are told,
  // and saving again adds it without SNMP.
  const lookFirst = expected && !found && !detect.look.isError && detect.ready

  // Who its neighbors are, once it is known how to ask.
  const askAround = (d: Detected | null) => ({
    queryKey: ['around-new', address ?? dns_name, folderId, d?.credential?.id],
    queryFn: () =>
      api<Around>('POST', '/devices/around', {
        address: address ?? dns_name,
        folder_id: folderId,
        credential_id: d?.credential?.id,
        leads: (d?.kind ?? what.id) === 'network' && d?.role !== 'wireless_ap',
      }),
    retry: false,
    // Asked again for each device, not each time the window gets the focus.
    staleTime: Infinity,
    gcTime: 0,
  })
  const around = useQuery({ ...askAround(found), enabled: !!found?.ok && !!found.credential && !detect.barred })
  const near = (found?.ok && around.data?.near) || []
  const connected = toSend(near, choice)

  const save = useMutation({
    mutationFn: async ({ again, found, read }: { again: boolean; found: Detected | null; read: Detected['offers'] }) => {
      const n = Number(port)
      const host = await api<Made>('POST', '/hosts', {
        folder_id: folderId,
        name: shownName.trim(),
        kind: found?.kind ?? what.id,
        address,
        dns_name,
        check_mode: mode,
        check_port: mode === 'tcp' && Number.isInteger(n) && n > 0 && n < 65_536 ? n : null,
        credential_id: found?.credential?.id,
        services: [...going.map(toService), ...read.map(toCheck)],
      })
      // The device is in: a tag that fails is set on its page instead.
      const set = await Promise.allSettled(Object.entries(tags).flatMap(([group, choice]) => (choice ? [api('PUT', `/hosts/${host.id}/tags/${group}`, { choice_id: Number(choice) })] : [])))
      // The same for how it is connected.
      const { body } = connected
      const placed = body.near.length > 0 || body.first ? await api('PUT', `/hosts/${host.id}/around`, body).then(() => null, (e: Error) => e) : null
      if (placed) toast.push({ kind: 'error', title: 'How it is connected was not saved', detail: `${placed.message} Set it on the page of ${host.name}.` })
      return { host, again, untagged: set.some((r) => r.status === 'rejected') }
    },
    onSuccess: async ({ host, again, untagged }) => {
      if (untagged) toast.push({ kind: 'error', title: 'Not all tags were set', detail: `Set them on the page of ${host.name}.` })
      void client.invalidateQueries()
      // A push check's address shows this once.
      if (host.services.some((s) => s.push?.path)) setMade({ host, again })
      else await addMore(host, again)
    },
  })

  const submit = async (again: boolean) => {
    if (!lookFirst) return save.mutate({ again, found, read })
    const d = await detect.look.mutateAsync().catch(() => null)
    if (!d?.ok) return
    // Its neighbors are shown before it is added: that is the time to say.
    // A UPS or a printer hardly knows any, and would only be slower to add.
    setAsking(true)
    const its = d.credential && d.kind === 'network' ? await client.fetchQuery(askAround(d)).catch(() => null) : null
    setAsking(false)
    if (its?.near.some((n) => n.host_id !== null)) {
      card.current?.scrollIntoView({ block: 'nearest' })
      toast.push({ kind: 'info', title: 'Look at how it is connected, then save' })
      return
    }
    const wanted = recommended(d.offers)
    save.mutate({ again, found: d, read: d.offers.filter((o) => wanted.has(offerKey(o.params))) })
  }

  // Then its neighbors that are to be added too.
  const addMore = async (host: Made, again: boolean) => {
    setMade(null)
    if (candidates(near, choice).length > 0) setMore({ host, again })
    else await finish(host, again)
  }

  const finish = async (host: Made, again: boolean) => {
    toast.push({ kind: 'success', title: `${host.name} was added`, detail: again ? undefined : 'First results show here in about a minute.' })
    setMore(null)
    if (again) {
      // The next one is often alike: same folder, tags and checks.
      setTarget('')
      setName(null)
      onFound(null)
      setPicks((all) => all.map((p) => ({ ...p, secrets: {}, open: false })))
      setMain((m) => m && { ...m, secrets: {} })
      save.reset()
      form.current?.querySelector('input')?.focus()
      return
    }
    flushSync(() => setSaved(true))
    // The form is done with: Back must not return to it.
    await navigate(back ?? `/hosts/${host.id}`, { replace: true })
  }

  const busy = save.isPending || detect.look.isPending || asking
  const taken = save.error instanceof ApiError && save.error.status === 409 ? `${save.error.message} Choose another, or add a service to that host instead.` : undefined
  const shown = save.error instanceof ApiError ? Object.keys(save.error.fields).filter((f) => ['name', 'address', 'dns_name', 'check_mode', 'check_port', 'folder_id'].includes(f) || f.startsWith('services.')) : []
  const wrong = [...going.map(titleOf), ...read.map((o) => o.name)].filter((_, n) => errorOf(save.error, n))
  const mainError = main ? errorOf(save.error, 0) : null
  const where = (
    <FolderPicker
      folders={folders.data}
      value={String(folderId ?? '')}
      onChange={(v) => {
        setFolder(v)
        // What answered stays; what did not can with this folder's credentials.
        if (!found?.ok) onFound(null)
        detect.look.reset()
      }}
      help="It takes its settings, such as how often to check, from here."
      error={fieldError(save.error, 'folder_id')}
    />
  )
  const about = (
    <Card title={what.title}>
      <div className={cx('grid gap-4 sm:grid-cols-2', !main && 'xl:grid-cols-[2fr_2fr_1fr_auto]')}>
        {what.target && (
          <TextInput
            label={what.target.label}
            required
            autoFocus
            autoCapitalize="none"
            spellCheck={false}
            value={target}
            onChange={(e) => {
              setTarget(e.target.value)
              if (found) onFound(null)
              detect.look.reset()
            }}
            onKeyDown={(e) => {
              // First see what is there.
              const look = e.key === 'Enter' && expected && !found && form.current?.querySelector<HTMLButtonElement>('[data-detect]')
              if (!look) return
              e.preventDefault()
              look.click()
            }}
            placeholder={what.target.example}
            help={what.target.hint}
            error={(what.into && fieldError(mainError, `params.${what.into}`)) || (fieldError(save.error, 'address') ?? fieldError(save.error, 'dns_name'))}
          />
        )}
        <TextInput label="Name" required autoFocus={!what.target} value={shownName} onChange={(e) => setName(e.target.value || null)} placeholder={what.nameExample} error={fieldError(save.error, 'name') ?? taken} />
        {!main && (
          <Select
            label="It is up when"
            value={mode}
            onChange={(e) => setMode(e.target.value as CheckMode)}
            options={[
              { value: 'icmp', label: 'it answers a ping' },
              { value: 'tcp', label: 'a port answers' },
              { value: 'none', label: 'no host check' },
            ]}
            error={fieldError(save.error, 'check_mode')}
          />
        )}
        {mode === 'tcp' && <TextInput label="Port to try" required inputMode="numeric" value={port} onChange={(e) => setPort(e.target.value)} placeholder="22" error={fieldError(save.error, 'check_port')} />}
      </div>
      {snmp && (
        <div className="mt-4 grid gap-4 border-t border-line pt-4 sm:grid-cols-[1fr_2fr]">
          {where}
          <div className="space-y-2">
            <DetectPanel detect={detect} found={found} optional={!expected} />
            {found?.kind && found.kind !== what.id && <p className="text-sm">It says what it is, so it is added as: {hostKind(found.kind).title}.</p>}
          </div>
        </div>
      )}
      {main && mainDef && (
        <div className="mt-4 space-y-4">
          <ServiceFields
            def={{ ...mainDef, fields: mainDef.fields.filter((f) => f.key !== what.into) }}
            value={main.params}
            onChange={(v) => setMain({ ...main, params: v })}
            secrets={main.secrets}
            onSecrets={(v) => setMain({ ...main, secrets: v })}
            error={mainError}
          />
        </div>
      )}
    </Card>
  )
  return (
    <form
      ref={form}
      className="grid gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        void submit(false)
      }}
    >
      <PageHeader
        title={what.add}
        actions={
          <Link to={hrefOf(params)} className={buttonClass('secondary')}>
            Monitor something else
          </Link>
        }
      />
      <UnsavedGuard query dirty={!saved && !made && (target !== (params.get('address') ?? '') || (name ?? '') !== (params.get('name') ?? ''))} />
      {!main && about}
      <div ref={card} className="empty:hidden">
        {found?.ok && (around.isFetching || near.length > 0) && (
          <Card title="How it is connected" detail={near.length > 0 ? 'Its neighbors, as it reports them. Change what is not right.' : undefined}>
            {near.length > 0 ? (
              <AroundTable near={near} choice={choice} onChange={setChoice} />
            ) : (
              <p role="status" className="text-sm text-muted">
                Asking who its neighbors are…
              </p>
            )}
          </Card>
        )}
      </div>
      <div className="grid items-start gap-5 xl:grid-cols-[3fr_2fr]">
        <div className="grid gap-5">
          {main && about}
          {what.id !== 'job' && (
            <Card title={main ? 'Also watch' : 'What should Sentinel watch?'} detail={main ? (what.also ?? 'if you like') : expected || found?.ok ? 'the recommended ones are checked' : 'the recommended one is checked'}>
              {expected && !found?.ok && <p className="mb-3 text-sm text-muted">What it has to offer over SNMP shows here once it answers. You can also add it now and do that later, on its page.</p>}
              {found?.ok && (
                <div className="mb-4">
                  <OfferList offers={found.offers} chosen={chosen} onChange={setChosen} />
                  {(found.kind ?? what.id) === 'network' && <p className="mt-3 text-sm text-muted">The traffic, errors and state of every port are always kept for its Interfaces page.</p>}
                  <h3 className="mb-1 mt-4 text-xs font-semibold text-muted">Over the network</h3>
                </div>
              )}
              <ul aria-label="Checks">
                {offered.map((p) => (
                  <PickRow key={p.id} pick={p} onChange={(part) => change(p.id, part)} onRemove={() => setPicks(picks.filter((x) => x.id !== p.id))} error={errorOf(save.error, going.indexOf(p))} />
                ))}
              </ul>
              <div className="mt-3">
                <Popover label="Add another check" title="Another check" align="left">
                  {(shut) => (
                    <ul>
                      {KINDS.map((k) => (
                        <li key={k.kind}>
                          <button
                            type="button"
                            className="w-full rounded-md px-3 py-2 text-left text-sm hover:bg-raised"
                            onClick={() => {
                              shut()
                              setPicks(withCheck(k.kind, picks, filled ? [filled.name] : []))
                            }}
                          >
                            <span className="block font-medium">{k.name}</span>
                            <span className="block text-xs text-muted">{k.about}</span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </Popover>
              </div>
            </Card>
          )}
        </div>
        <Card title={snmp ? 'Finish' : 'Where it goes'}>
          <div className="space-y-4">
            {!snmp && where}
            <details className="rounded-lg border border-line px-4 py-3">
              <summary className="cursor-pointer text-sm font-medium">Tags</summary>
              <div className="mt-4 grid gap-4 sm:grid-cols-2">
                {groups.data?.map((g) => (
                  <Select
                    key={g.id}
                    label={g.name}
                    value={tags[g.id] ?? ''}
                    onChange={(e) => setTags({ ...tags, [g.id]: e.target.value })}
                    options={[{ value: '', label: 'Folder or automatic' }, ...g.choices.map((c) => ({ value: String(c.id), label: c.name }))]}
                  />
                ))}
              </div>
            </details>
            <p className="rounded-lg bg-raised px-4 py-3 text-sm">
              <strong className="font-semibold">On save:</strong> {lookFirst ? 'Sentinel asks the device what it is, and starts the recommended checks.' : summary(mode !== 'none', count)}
              {connected.count > 0 && ` ${connections(connected.count)} ${connected.count === 1 ? 'is' : 'are'} set.`}
              {expected && !lookFirst && !found?.ok && ' It will not be read over SNMP.'}
            </p>
            {!taken && <FormError error={save.error} shown={shown} />}
            {wrong.length > 0 && (
              <p role="alert" className="text-sm text-crit">
                Look at the settings of {wrong.join(', ')}. Nothing was added yet.
              </p>
            )}
            <div className="flex flex-wrap justify-end gap-2">
              <Button busy={save.isPending && save.variables.again} disabled={busy || !!detect.barred} onClick={() => form.current?.reportValidity() && void submit(true)}>
                Save and add another
              </Button>
              <Button variant="primary" type="submit" busy={save.isPending && !save.variables.again} disabled={busy || !!detect.barred}>
                Save
              </Button>
            </div>
          </div>
        </Card>
      </div>
      {made && <PushUrlsDialog name={made.host.name} services={made.host.services} onDone={() => void addMore(made.host, made.again)} />}
      {more && (
        <AddSeveralDialog
          candidates={candidates(near, choice)}
          folder={more.host.folder_id}
          onAdded={(added) => putBehind(more.host.id, near, choice, added).catch((e: Error) => toast.push({ kind: 'error', title: 'They were added, but not put behind it', detail: e.message }))}
          onClose={() => void finish(more.host, more.again)}
        />
      )}
    </form>
  )
}

function summary(host: boolean, services: number): string {
  const s = services === 1 ? '1 service' : `${services} services`
  if (!host) return services ? `${s} will start.` : 'nothing will be checked yet.'
  return services ? `the host check and ${s} will start.` : 'the host check will start.'
}
