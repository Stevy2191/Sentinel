import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Button, buttonClass, cx } from '../ui'
import { oneValue, useSnmpHosts, type MibEntry, type SnmpAnswer } from './mibs'

/** Asks a host's device for what is chosen in the tree. */
export function AskCard({ entry }: { entry: MibEntry }) {
  const me = useMe()
  const hosts = useSnmpHosts()
  const [id, setId] = useState('')
  const host = hosts.find((h) => String(h.id) === id)
  const ask = useMutation({ mutationFn: (what: { host: number; at: string; walk: boolean }) => api<SnmpAnswer>('POST', `/hosts/${what.host}/tools/snmp`, { at: what.at, walk: what.walk }) })
  const single = oneValue(entry)
  const got = ask.data
  return (
    <section aria-label="Test against a host" className="flex min-h-64 min-w-0 flex-1 flex-col gap-3 rounded-xl border border-line bg-surface p-5 text-sm">
      <div className="flex flex-wrap items-center gap-3">
        <h2 className="text-base font-semibold">Test against a host</h2>
        <select
          aria-label="Host"
          value={id}
          onChange={(e) => {
            setId(e.target.value)
            ask.reset()
          }}
          className="h-9 max-w-56 rounded-md border border-line bg-bg px-2"
        >
          {!host && <option value="">Choose…</option>}
          {hosts.map((h) => (
            <option key={h.id} value={h.id}>
              {h.name}
            </option>
          ))}
        </select>
        <Button disabled={!host || !single || ask.isPending} onClick={() => host && single && ask.mutate({ host: host.id, at: single, walk: false })}>
          Get
        </Button>
        <Button disabled={!host || !entry.oid || ask.isPending} onClick={() => host && ask.mutate({ host: host.id, at: entry.oid, walk: true })}>
          Walk subtree
        </Button>
        {host && entry.module && entry.readable && can(me, 'settings.manage') && (
          <Link to={`/config/snmp-checks?${new URLSearchParams({ host: String(host.id), mib: entry.module, find: entry.name })}`} className={cx(buttonClass('primary'), 'ml-auto')}>
            Monitor this…
          </Link>
        )}
      </div>
      <FormError error={ask.error} />
      {ask.isPending && <p className="text-muted">Asking {host?.name}…</p>}
      {got && (
        <div role="status" className="min-h-0 flex-1 basis-40 overflow-y-auto rounded-lg border border-line bg-bg p-3 font-mono text-xs leading-relaxed [overflow-wrap:anywhere]">
          {got.values.map((v) => (
            <p key={v.oid}>
              {v.name} = {v.value} {v.unit}
            </p>
          ))}
          <p className={got.ok ? 'text-muted' : 'text-crit'}>
            {got.message}
            {got.ok && ` It took ${got.took_ms.toLocaleString('en-US')} ms, with the credential “${got.credential}”.`}
            {got.more && ' There is more than this.'}
          </p>
        </div>
      )}
    </section>
  )
}
