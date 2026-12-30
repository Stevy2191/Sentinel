import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fromDraft, toDraft } from '../host/host-draft'
import { reachBy, type Host } from '../host/host'
import type { Service } from '../service/service'
import { Button, Modal, useToast } from '../ui'
import { DetectPanel } from './DetectPanel'
import { useDetect } from './use-detect'
import { offerKey, recommended, sameKey, toCheck, type Detected } from './devices'
import { OfferList } from './OfferList'

interface SnmpDialogProps {
  host: Host
  onClose: () => void
}

/** Watches a host over SNMP, or more of it. What it was checked for before
 * stays, with its history. */
export function SnmpDialog({ host, onClose }: SnmpDialogProps) {
  const client = useQueryClient()
  const toast = useToast()
  const [found, setFound] = useState<Detected | null>(null)
  const [chosen, setChosen] = useState<Set<string>>(new Set())
  const services = useQuery({ queryKey: ['host', host.id, 'services'], queryFn: ({ signal }) => api<Service[]>('GET', `/hosts/${host.id}/services`, undefined, signal) })
  const here = new Set(services.data?.filter((s) => s.kind === 'snmp').map((s) => offerKey(s.params)))
  // One full disk is one problem.
  const byAgent = new Set(services.data?.filter((s) => s.kind === 'agent').map((s) => sameKey(s.params)))
  const isNew = (o: { params: Record<string, unknown> }) => !here.has(offerKey(o.params)) && !byAgent.has(sameKey(o.params))
  const detect = useDetect({
    address: reachBy(host) ?? '',
    folder: host.folder_id,
    found,
    onFound: (d) => {
      setFound(d)
      const fresh = d?.offers.filter(isNew) ?? []
      // With checks already chosen, a person picks what else.
      setChosen(here.size ? new Set() : recommended(fresh))
    },
  })
  const offers = found?.offers.filter(isNew) ?? []
  const going = offers.filter((o) => chosen.has(offerKey(o.params)))
  const save = useMutation({
    mutationFn: async () => {
      const id = found?.credential?.id
      if (id !== undefined) {
        const all = await api<Array<{ key: string; value: unknown }>>('GET', `/hosts/${host.id}/settings`)
        const tried = all.find((s) => s.key === 'snmp.credentials')?.value
        if (!Array.isArray(tried) || !tried.includes(id)) await api('PUT', `/hosts/${host.id}/settings/snmp.credentials`, { value: [id] })
      }
      if (host.kind === 'device' && found?.kind) await api('PUT', `/hosts/${host.id}`, { ...fromDraft(toDraft(host)), kind: found.kind })
      // One after the other: the first brings the one they all need.
      for (const o of going) await api('POST', `/hosts/${host.id}/services`, toCheck(o))
    },
    onSuccess: () => {
      toast.push({ kind: 'success', title: going.length === 1 ? '1 service was added' : `${going.length} services were added`, detail: 'First results show here in about a minute.' })
      onClose()
    },
    // Some may be in even when one was refused.
    onSettled: () => client.invalidateQueries(),
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={here.size ? `Watch more of ${host.name}` : `Read ${host.name} over SNMP`}
      size="lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} disabled={going.length === 0} onClick={() => save.mutate()}>
            {going.length === 0 ? 'Add' : going.length === 1 ? 'Add 1 service' : `Add ${going.length} services`}
          </Button>
        </>
      }
    >
      <div className="space-y-5">
        <DetectPanel detect={detect} found={found} />
        {found?.ok && (offers.length ? <OfferList offers={offers} chosen={chosen} onChange={setChosen} /> : <p className="text-sm">Everything it has to offer is watched already.</p>)}
        {save.isError && (
          <p role="alert" className="text-sm text-crit">
            {save.error.message}
          </p>
        )}
      </div>
    </Modal>
  )
}
