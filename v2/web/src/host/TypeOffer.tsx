import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { Button, useToast } from '../ui'
import type { Host } from './host'
import { fromDraft, toDraft } from './host-draft'
import { hostKind, type HostKind } from './host-kinds'

const LOOKS_LIKE: Partial<Record<HostKind, string>> = { network: 'a network device', ups: 'a UPS', printer: 'a printer' }

const key = (host: number, kind: HostKind) => `sentinel.type-kept.${host}.${kind}`

function wasKept(host: number, kind: HostKind) {
  try {
    return localStorage.getItem(key(host, kind)) !== null
  } catch {
    return false
  }
}

/** What the host says it is over SNMP, when it was added as something else. */
export function TypeOffer({ host, kind }: { host: Host; kind: HostKind }) {
  const client = useQueryClient()
  const toast = useToast()
  const [kept, setKept] = useState(() => wasKept(host.id, kind))
  const change = useMutation({
    mutationFn: () => api('PUT', `/hosts/${host.id}`, { ...fromDraft(toDraft(host)), kind }),
    onSuccess: async () => {
      await client.invalidateQueries()
      toast.push({ kind: 'success', title: 'Type changed', detail: `${host.name} is now a ${hostKind(kind).title}.` })
    },
    onError: (e) => toast.push({ kind: 'error', title: 'Could not change the type', detail: e.message }),
  })
  const what = LOOKS_LIKE[kind]
  if (kept || !what) return null
  const keep = () => {
    setKept(true)
    try {
      localStorage.setItem(key(host.id, kind), '1')
    } catch {
      // Private browsing: it lasts until the page closes.
    }
  }
  return (
    <div role="group" aria-label="Type of this host" className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-xl border border-line bg-surface px-5 py-3 text-sm">
      <p>
        This is {what}, but its type is <strong className="font-semibold">{hostKind(host.kind).title}</strong>. Change it to see the page made for it?
      </p>
      <div className="ml-auto flex gap-2">
        <Button onClick={keep}>Keep it</Button>
        <Button variant="primary" busy={change.isPending} onClick={() => change.mutate()}>
          Change to {hostKind(kind).title}
        </Button>
      </div>
    </div>
  )
}
