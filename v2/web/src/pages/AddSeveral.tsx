import { useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useNavigate, useSearchParams } from 'react-router'
import { AddTabs } from '../add/AddTabs'
import { GroupCard } from '../add/GroupCard'
import { TEMPLATE, chosenOf, each, goes, groupsOf, nameOf, rowsOf, targetOf, toHost, toLook, twice, type Line, type Looked, type Row } from '../add/several'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { PageHeader } from '../app/PageHeader'
import { canEverywhere, useMe } from '../auth/session'
import { useCredentialChoices } from '../credentials/credentials'
import { count, inParts, usePolicies } from '../discovery/discovery'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { folderPath, useFolders } from '../inventory/queries'
import { save as saveFile } from '../graphs/export'
import { Button, Card, Select, cx, useToast } from '../ui'

/** Looked at, and sent, at the same time. */
const AT_ONCE = 4
/** So many in one request: the button can say how far it is. */
const SENT = 25

interface Result {
  host: { id: number; name: string } | null
  services: number
  error: string | null
}

/** Many hosts from a list: Sentinel looks at each, and what is alike is
 * reviewed together. */
export function AddSeveral() {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const [params] = useSearchParams()
  const me = useMe()
  const folders = useFolders()
  const everywhere = canEverywhere(me, 'inventory.edit') && me.access.scope.length === 0
  const policies = usePolicies(everywhere)
  const [text, setText] = useState('')
  const [picked, setPicked] = useState(params.get('folder') ?? '')
  const [policy, setPolicy] = useState('')
  const [rows, setRows] = useState<Row[] | null>(null)
  const [saved, setSaved] = useState(false)
  const [sent, setSent] = useState(0)
  const file = useRef<HTMLInputElement>(null)
  /** Answers for a list that was read again since do not count. */
  const round = useRef(0)
  const folder = Number(picked) || (folders.data?.[0]?.id ?? 1)
  const folderName = (id: number) => {
    const f = folders.data?.find((x) => x.id === id)
    return f ? folderPath(f) : ''
  }
  const change = (key: number, next: (r: Row) => Row) => setRows((all) => all && all.map((r) => (r.key === key ? next(r) : r)))
  const leaveOut = (key: number) => setRows((all) => all && all.filter((r) => r.key !== key))

  const look = async (some: Row[], credential?: number) => {
    const mine = round.current
    const keys = new Set(some.map((r) => r.key))
    setRows((all) => all && all.map((r) => (keys.has(r.key) ? { ...r, seen: null, failed: null, refused: null } : r)))
    await each(some, AT_ONCE, async (r) => {
      if (mine !== round.current) return
      const body = { address: targetOf(r), folder_id: r.typed.folder ?? r.folder?.id ?? folder, policy_id: Number(policy) || null, credential_ids: credential ? [credential] : [] }
      const got = await api<Looked>('POST', '/hosts/several/look', body).then(
        (seen) => ({ seen, failed: null }),
        (e: Error) => ({ seen: null, failed: e.message }),
      )
      if (mine === round.current) change(r.key, (now) => ({ ...now, ...got }))
    })
  }
  const read = useMutation({
    mutationFn: () => api<Line[]>('POST', '/hosts/several/read', { text }),
    onSuccess: (lines) => {
      round.current += 1
      save.reset()
      const all = rowsOf(lines)
      setRows(all)
      void look(all.filter(toLook))
    },
  })

  const looked = rows?.filter(toLook) ?? []
  const waiting = looked.filter((r) => !r.seen && !r.failed).length
  const going = rows?.filter(goes) ?? []
  const known = rows?.filter((r) => !r.error && r.host) ?? []
  const attention = rows?.filter((r) => r.error || (toLook(r) && !goes(r) && (r.seen || r.failed))) ?? []
  const taken = twice(rows ?? [])
  const services = going.reduce((n, r) => n + chosenOf(r).length, 0)

  const save = useMutation({
    mutationFn: async () => {
      const refused = new Map<number, string>()
      let added = 0
      const send = async (dry_run: boolean) => {
        setSent(0)
        for (const part of inParts(going, SENT)) {
          const all = await api<Result[]>('POST', '/hosts/several/add', { dry_run, hosts: part.map((r) => toHost(r, folder)) })
          part.forEach((r, n) => {
            const why = all[n]?.error
            if (why) refused.set(r.key, why)
            else if (!dry_run) added += 1
          })
          if (!dry_run) setSent((n) => n + part.length)
        }
      }
      // First without saving: a list goes in as a whole, or not at all.
      await send(true)
      if (refused.size === 0) await send(false)
      return { refused, added }
    },
    onSuccess: async ({ refused, added }) => {
      setRows((all) => all && all.map((r) => ({ ...r, refused: refused.get(r.key) ?? null })))
      if (added > 0) toast.push({ kind: 'success', title: `${count(added, 'host was', 'hosts were')} added`, detail: 'First results show in about a minute.' })
      void client.invalidateQueries()
      if (refused.size > 0) return
      flushSync(() => setSaved(true))
      await navigate('/hosts')
    },
    // Some parts may be in already: those show as known the next time.
    onError: () => void client.invalidateQueries(),
  })
  const upload = async (f: File | undefined) => {
    if (f) setText(await f.text())
  }
  const bad = going.some((r) => !nameOf(r).trim()) || taken.size > 0
  return (
    <div className="flex min-h-full flex-col gap-4">
      <PageHeader title="Add host" />
      <AddTabs at="several" />
      <UnsavedGuard dirty={!saved && text.trim() !== ''} />
      <div className="grid flex-1 items-stretch gap-5 lg:grid-cols-[22rem_minmax(0,1fr)]">
        <form
          className="flex flex-col gap-4 self-start rounded-xl border border-line bg-surface p-5 lg:sticky lg:top-0"
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => {
            const [f] = e.dataTransfer.files
            if (!f) return
            e.preventDefault()
            void upload(f)
          }}
          onSubmit={(e) => {
            e.preventDefault()
            read.mutate()
          }}
        >
          <label htmlFor="list" className="font-semibold">
            Your list
          </label>
          <textarea
            id="list"
            required
            spellCheck={false}
            aria-invalid={!!fieldError(read.error, 'text') || undefined}
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={'10.20.40.14\nannex-acc-06\n10.20.41.0/28\napp-07.example.org'}
            className="h-[max(16rem,calc(100vh-39rem))] w-full resize-none rounded-md border border-line bg-bg px-3 py-2 font-mono text-sm placeholder:text-muted/70 aria-[invalid=true]:border-crit"
          />
          {fieldError(read.error, 'text') && <p className="text-sm text-crit">{fieldError(read.error, 'text')}</p>}
          <p className="text-xs text-muted">One on each line: an address, a name or a small range. Or a CSV file with the columns name, address, site and labels.</p>
          <div className="flex flex-wrap gap-2">
            <input ref={file} type="file" accept=".csv,.txt,text/csv,text/plain" className="hidden" aria-label="CSV file" onChange={(e) => void upload(e.target.files?.[0]).then(() => file.current && (file.current.value = ''))} />
            <Button size="sm" type="button" onClick={() => file.current?.click()}>
              Upload CSV
            </Button>
            <Button size="sm" type="button" onClick={() => saveFile('hosts-template.csv', new Blob([TEMPLATE], { type: 'text/csv;charset=utf-8' }))}>
              Download template
            </Button>
          </div>
          <Select label="Folder for those without a site" value={String(folder)} onChange={(e) => setPicked(e.target.value)} options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))} />
          {!!policies.data?.policies.length && <Select label="Look for" value={policy} onChange={(e) => setPolicy(e.target.value)} options={[{ value: '', label: 'Everything' }, ...policies.data.policies.map((p) => ({ value: String(p.id), label: p.name }))]} />}
          <FormError error={read.error} shown={['text']} />
          <Button variant={rows ? 'secondary' : 'primary'} type="submit" busy={read.isPending} disabled={!text.trim() || waiting > 0}>
            {rows ? 'Look again' : 'Look at them'}
          </Button>
        </form>
        <div className="flex min-w-0 flex-col gap-4">
          {!rows && <div className="flex flex-1 items-center justify-center rounded-xl border border-dashed border-line px-6 py-16 text-center text-sm text-muted">What Sentinel finds shows here, in groups of devices that are alike.</div>}
          {waiting > 0 && (
            <div role="status" className="rounded-xl border border-line bg-surface px-5 py-4 text-sm">
              Looking at them: {looked.length - waiting} of {looked.length}
              <progress className="mt-2 block h-1.5 w-full accent-brand" aria-label="Looked at" value={looked.length - waiting} max={looked.length} />
            </div>
          )}
          {groupsOf(rows ?? []).map((g) => (
            <div key={g.key} className="space-y-2">
              <GroupCard group={g} usual={folder} folderName={folderName} taken={taken} onChange={change} onLeaveOut={leaveOut} />
              {g.key === '-quiet' && waiting === 0 && <TryOther folder={folder} many={g.rows.length} onTry={(id) => void look(g.rows, id)} />}
            </div>
          ))}
          {attention.length > 0 && <NeedLook rows={attention} onChange={change} onLeaveOut={leaveOut} onLook={(r) => void look([r])} />}
          {rows && waiting === 0 && (
            // Reaches into the page's padding, so that no text shows below it.
            <div className="sticky -bottom-4 -mb-4 mt-auto bg-bg pb-4 lg:-bottom-7 lg:-mb-7 lg:pb-7">
              <div className="flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface px-5 py-4">
                <p className="min-w-0 flex-1 text-sm">
                  <strong className="font-semibold">On save:</strong> {going.length === 0 ? 'nothing yet.' : `${count(going.length, 'host')} with ${count(services, 'service')}.`}
                  {known.length > 0 && (
                    <span className="text-muted" title={known.map((r) => `${targetOf(r)}: ${r.host?.name}`).join('\n')}>
                      {' '}
                      {count(known.length, 'is', 'are')} monitored already and left out.
                    </span>
                  )}
                  {going.some((r) => r.refused) && <span className="text-crit"> Nothing was added yet: see what is red above.</span>}
                </p>
                <Button variant="primary" busy={save.isPending} disabled={going.length === 0 || bad} onClick={() => save.mutate()}>
                  {save.isPending && sent > 0 ? `${sent} of ${going.length}` : `Add ${count(going.length, 'host')}`}
                </Button>
                <div className="basis-full empty:hidden">
                  <FormError error={save.error} />
                </div>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  )
}

/** Those that say nothing over SNMP may only want another credential. */
function TryOther({ folder, many, onTry }: { folder: number; many: number; onTry: (id: number) => void }) {
  const choices = useCredentialChoices({ folder })
  const usable = choices.data?.filter((c) => c.allowed === 'yes') ?? []
  if (usable.length === 0) return null
  return (
    <label className="flex items-center justify-end gap-2 text-sm text-muted">
      Try another credential on {many === 1 ? 'it' : `the ${many}`}
      <select className="h-9 rounded-md border border-line bg-bg px-2.5 text-sm text-fg" value="" onChange={(e) => e.target.value && onTry(Number(e.target.value))}>
        <option value="">Choose…</option>
        {usable.map((c) => (
          <option key={c.id} value={c.id}>
            {c.name}
          </option>
        ))}
      </select>
    </label>
  )
}

function NeedLook({ rows, onChange, onLeaveOut, onLook }: { rows: Row[]; onChange: (key: number, next: (r: Row) => Row) => void; onLeaveOut: (key: number) => void; onLook: (r: Row) => void }) {
  return (
    <Card title="Need a look" detail={String(rows.length)} className="border-warn/40">
      <div className="md:max-h-80 overflow-y-auto">
        <table className="w-full text-sm" aria-label="Need a look">
          <tbody>
            {rows.map((r) => (
              <tr key={r.key} className="border-b border-line/60 last:border-0">
                <td className="whitespace-nowrap py-2 pr-4 font-mono">{targetOf(r) || r.name || `Line ${r.line}`}</td>
                <td className="py-2 pr-4">{r.error ? `Line ${r.line}: ${r.error}` : (r.failed ?? r.seen?.message)}</td>
                <td className={cx('whitespace-nowrap py-2 text-right')}>
                  {!r.error && r.seen?.result === 'unknown' && <TypeAddress row={r} onLook={(address) => {
                    const next = { ...r, address }
                    onChange(r.key, () => next)
                    onLook(next)
                  }} />}
                  {!r.error && r.seen?.result === 'silent' && (
                    <Button size="sm" onClick={() => onChange(r.key, (now) => ({ ...now, anyway: true }))}>
                      Add with ping only
                    </Button>
                  )}
                  {r.failed && (
                    <Button size="sm" onClick={() => onLook(r)}>
                      Try again
                    </Button>
                  )}
                  <button type="button" aria-label={`Leave out ${targetOf(r) || `line ${r.line}`}`} title="Leave out" className="ml-4 text-muted hover:text-fg" onClick={() => onLeaveOut(r.key)}>
                    ✕
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Card>
  )
}

function TypeAddress({ row, onLook }: { row: Row; onLook: (address: string) => void }) {
  const [address, setAddress] = useState('')
  return (
    <form
      className="inline-flex gap-2"
      onSubmit={(e) => {
        e.preventDefault()
        if (address.trim()) onLook(address.trim())
      }}
    >
      <input aria-label={`Address of ${targetOf(row)}`} placeholder="Type its address" className="h-8 w-40 rounded-md border border-line bg-bg px-2.5 font-mono text-sm" value={address} onChange={(e) => setAddress(e.target.value)} />
      <Button size="sm" type="submit" disabled={!address.trim()}>
        Look
      </Button>
    </form>
  )
}
