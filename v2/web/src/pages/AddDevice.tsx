import { useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { OFFERED, chosen, errorOf, extraPick, nameFrom, parseTarget, toService, type Pick } from '../add/picks'
import { PickRow } from '../add/PickRow'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { PageHeader } from '../app/PageHeader'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import type { CheckMode, Host } from '../host/host'
import { folderPath, useFolders, useTagGroups } from '../inventory/queries'
import { KINDS } from '../service/kinds'
import { PushUrl } from '../service/PushUrl'
import type { Service } from '../service/service'
import { Button, Card, Modal, Popover, Select, TextInput, useToast } from '../ui'

type Made = Host & { services: Service[] }

/** An address, what to watch there, and where it goes. */
export function AddDevice() {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const [params] = useSearchParams()
  const folders = useFolders()
  const groups = useTagGroups()
  const form = useRef<HTMLFormElement>(null)
  const [target, setTarget] = useState('')
  const [name, setName] = useState<string | null>(null)
  const [mode, setMode] = useState<CheckMode>('icmp')
  const [port, setPort] = useState('')
  const [picks, setPicks] = useState(OFFERED)
  const [folder, setFolder] = useState(params.get('folder') ?? '')
  const [tags, setTags] = useState<Record<number, string>>({})
  const [made, setMade] = useState<{ host: Made; again: boolean } | null>(null)
  const [saved, setSaved] = useState(false)

  const { address, dns_name } = parseTarget(target)
  const shownName = name ?? nameFrom(target)
  const going = chosen(picks, dns_name !== null)
  const change = (id: string, part: Partial<Pick>) => setPicks((all) => all.map((p) => (p.id === id ? { ...p, ...part } : p)))

  const save = useMutation({
    mutationFn: async (again: boolean) => {
      const n = Number(port)
      const host = await api<Made>('POST', '/hosts', {
        folder_id: folder ? Number(folder) : (folders.data?.[0]?.id ?? undefined),
        name: shownName.trim(),
        address,
        dns_name,
        check_mode: mode,
        check_port: mode === 'tcp' && Number.isInteger(n) && n > 0 && n < 65_536 ? n : null,
        services: going.map(toService),
      })
      // The device is in: a tag that fails is set on its page instead.
      const set = await Promise.allSettled(Object.entries(tags).flatMap(([group, choice]) => (choice ? [api('PUT', `/hosts/${host.id}/tags/${group}`, { choice_id: Number(choice) })] : [])))
      return { host, again, untagged: set.some((r) => r.status === 'rejected') }
    },
    onSuccess: async ({ host, again, untagged }) => {
      if (untagged) toast.push({ kind: 'error', title: 'Not all tags were set', detail: `Set them on the page of ${host.name}.` })
      void client.invalidateQueries()
      // A push check's address shows this once.
      if (host.services.some((s) => s.push?.path)) setMade({ host, again })
      else await finish(host, again)
    },
  })

  const finish = async (host: Made, again: boolean) => {
    toast.push({ kind: 'success', title: `${host.name} was added`, detail: again ? undefined : 'First results show here in about a minute.' })
    setMade(null)
    if (again) {
      // The next one is often alike: same folder, tags and checks.
      setTarget('')
      setName(null)
      setPicks((all) => all.map((p) => ({ ...p, secrets: {}, open: false })))
      save.reset()
      form.current?.querySelector('input')?.focus()
      return
    }
    flushSync(() => setSaved(true))
    await navigate(`/hosts/${host.id}`)
  }

  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  const shown = save.error instanceof ApiError ? Object.keys(save.error.fields).filter((f) => ['name', 'address', 'dns_name', 'check_mode', 'check_port', 'folder_id'].includes(f) || f.startsWith('services.')) : []
  const wrong = going.filter((_, n) => errorOf(save.error, n))
  return (
    <form
      ref={form}
      className="grid gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate(false)
      }}
    >
      <PageHeader title="Add device" detail="Type an address, check what to watch, save." />
      <UnsavedGuard dirty={!saved && !made && (target !== '' || !!name)} />
      <Card title="Device">
        <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-[2fr_2fr_1fr_auto]">
          <TextInput
            label="Address or DNS name"
            required
            autoFocus
            autoCapitalize="none"
            spellCheck={false}
            value={target}
            onChange={(e) => setTarget(e.target.value)}
            placeholder="10.20.0.2"
            error={fieldError(save.error, 'address') ?? fieldError(save.error, 'dns_name')}
          />
          <TextInput label="Name" required value={shownName} onChange={(e) => setName(e.target.value || null)} placeholder="core-sw-01" error={fieldError(save.error, 'name') ?? taken} />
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
          {mode === 'tcp' && <TextInput label="Port to try" required inputMode="numeric" value={port} onChange={(e) => setPort(e.target.value)} placeholder="22" error={fieldError(save.error, 'check_port')} />}
        </div>
      </Card>
      <div className="grid items-start gap-5 xl:grid-cols-[3fr_2fr]">
        <Card title="What should Sentinel watch?" detail="the recommended one is checked">
          <ul aria-label="Checks">
            {picks
              .filter((p) => dns_name !== null || !p.named)
              .map((p) => (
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
                          setPicks([...picks, extraPick(k.kind, picks)])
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
        <Card title="Where and what">
          <div className="space-y-4">
            <Select
              label="Folder"
              value={folder || String(folders.data?.[0]?.id ?? '')}
              onChange={(e) => setFolder(e.target.value)}
              options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))}
              help="It takes its settings, such as how often to check, from here."
              error={fieldError(save.error, 'folder_id')}
            />
            <details className="rounded-lg border border-line px-4 py-3">
              <summary className="cursor-pointer text-sm font-medium">Tags</summary>
              <div className="mt-4 grid gap-4 sm:grid-cols-2">
                {groups.data?.map((g) => (
                  <Select
                    key={g.id}
                    label={g.name}
                    value={tags[g.id] ?? ''}
                    onChange={(e) => setTags({ ...tags, [g.id]: e.target.value })}
                    options={[{ value: '', label: 'From its folder, or automatic' }, ...g.choices.map((c) => ({ value: String(c.id), label: c.name }))]}
                  />
                ))}
              </div>
            </details>
            <p className="rounded-lg bg-raised px-4 py-3 text-sm">
              <strong className="font-semibold">On save:</strong> {summary(mode !== 'none', going.length)}
            </p>
            {!taken && <FormError error={save.error} shown={shown} />}
            {wrong.length > 0 && (
              <p role="alert" className="text-sm text-crit">
                Look at the settings of {wrong.map((p) => p.label).join(', ')}. Nothing was added yet.
              </p>
            )}
            <div className="flex flex-wrap justify-end gap-2">
              <Button busy={save.isPending && save.variables} disabled={save.isPending} onClick={() => form.current?.reportValidity() && save.mutate(true)}>
                Save and add another
              </Button>
              <Button variant="primary" type="submit" busy={save.isPending && !save.variables} disabled={save.isPending}>
                Save device
              </Button>
            </div>
          </div>
        </Card>
      </div>
      <p className="text-sm text-muted">
        One like a device you have? Open it under{' '}
        <Link to="/hosts" className="text-brand hover:underline">
          Hosts
        </Link>{' '}
        and choose More, then Clone.
      </p>
      {made && (
        <Modal
          open
          onClose={() => void finish(made.host, made.again)}
          title={`${made.host.name} was added`}
          footer={
            <Button variant="primary" onClick={() => void finish(made.host, made.again)}>
              Done
            </Button>
          }
        >
          <div className="space-y-5">
            {made.host.services.map(
              (s) =>
                s.push?.path && (
                  <section key={s.id} aria-label={s.name} className="space-y-2">
                    <h3 className="text-sm font-semibold">{s.name}</h3>
                    <PushUrl path={s.push.path} />
                  </section>
                ),
            )}
          </div>
        </Modal>
      )}
    </form>
  )
}

function summary(host: boolean, services: number): string {
  const s = services === 1 ? '1 service' : `${services} services`
  if (!host) return services ? `${s} will start.` : 'nothing will be checked yet.'
  return services ? `the host check and ${s} will start.` : 'the host check will start.'
}
