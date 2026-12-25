import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { offerKey, toCheck } from '../devices/devices'
import { FormError } from '../feedback/FormError'
import type { Host } from '../host/host'
import { useProfiles, type ProfilePreview, type ProfileTry } from '../profiles/profiles'
import type { Service } from '../service/service'
import { Button, Modal } from '../ui'
import { metricsOf, type CustomCheck, type CustomProfile } from './checks'

interface Done {
  ok: boolean
  text: string
}

const why = (e: unknown) => (e instanceof Error ? e.message : 'It did not work.')

/** Adds what a device has of these to the host. */
async function addTo(host: number, profile: string, metrics: Set<string>): Promise<Done> {
  try {
    const services = await api<Service[]>('GET', `/hosts/${host}/services`)
    const here = new Set(services.filter((s) => s.kind === 'snmp').map((s) => offerKey(s.params)))
    const got = await api<ProfileTry>('POST', '/device-profiles/test', { host_id: host, id: profile })
    const offers = got.values.filter((o) => metrics.has(String(o.params.metric)))
    const fresh = offers.filter((o) => !here.has(offerKey(o.params)))
    if (offers.length === 0) return got.ok ? { ok: true, text: 'Has none of these values.' } : { ok: false, text: got.message }
    for (const o of fresh) await api('POST', `/hosts/${host}/services`, toCheck(o))
    return { ok: true, text: fresh.length === 0 ? 'Has them already.' : fresh.length === 1 ? '1 service was added.' : `${fresh.length} services were added.` }
  } catch (e) {
    return { ok: false, text: why(e) }
  }
}

/** Shows which hosts get the checks, saves the profile and adds them. */
export function StartDialog({ host, checks, onClose }: { host: Host; checks: CustomCheck[]; onClose: () => void }) {
  const client = useQueryClient()
  const profiles = useProfiles()
  const [without, setWithout] = useState<ReadonlySet<number>>(new Set())
  const [done, setDone] = useState<ReadonlyMap<number, Done>>(new Map())
  const [at, setAt] = useState<number | 'saving' | 'end'>()
  const [error, setError] = useState<unknown>()
  const watched = checks.filter((c) => c.recommend === 'watch')
  const plan = useQuery({
    queryKey: ['snmp-checks', 'plan', host.id, checks],
    queryFn: async ({ signal }) => {
      const profile = await api<CustomProfile>('POST', '/snmp-checks/profile', { host_id: host.id, checks }, signal)
      return { profile, preview: await api<ProfilePreview>('POST', '/device-profiles/preview', { source: profile.source }, signal) }
    },
    gcTime: 0,
    refetchOnWindowFocus: false,
    retry: false,
  })
  const hosts = plan.data?.preview.hosts ?? []
  const going = watched.length ? hosts.filter((h) => !without.has(h.id)) : []
  const running = at !== undefined && at !== 'end'
  const start = async () => {
    if (!plan.data) return
    const { profile, preview } = plan.data
    setError(undefined)
    setAt('saving')
    try {
      const hidden = profiles.data?.find((p) => p.own && p.id === profile.id)?.hidden ?? false
      await api('PUT', `/device-profiles/${profile.id}`, { source: profile.source, hidden })
    } catch (e) {
      setError(e)
      setAt(undefined)
      return
    }
    const metrics = metricsOf(preview.checks, watched.map((c) => c.oid))
    // One after another: each device is asked first.
    for (const h of going) {
      setAt(h.id)
      const result = await addTo(h.id, profile.id, metrics)
      setDone((all) => new Map(all).set(h.id, result))
    }
    setAt('end')
    void client.invalidateQueries()
  }
  const total = plan.data?.preview.hosts_total ?? 0
  return (
    <Modal
      open
      onClose={() => {
        if (!running) onClose()
      }}
      title={watched.length === 1 ? 'Monitor 1 value' : `Monitor ${watched.length} values`}
      footer={
        at === 'end' ? (
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            <Button onClick={onClose} disabled={running}>
              Cancel
            </Button>
            <Button variant="primary" busy={running} disabled={!plan.data || profiles.isPending} onClick={() => void start()}>
              {going.length === 0 ? 'Save' : going.length === 1 ? 'Start on 1 host' : `Start on ${going.length} hosts`}
            </Button>
          </>
        )
      }
    >
      <div className="space-y-4 text-sm">
        {plan.isPending && <p className="text-muted">Looking for devices like {host.name}…</p>}
        {plan.isError && <FormError error={plan.error} />}
        {plan.data && (
          <>
            <p>
              This is {plan.data.profile.adds_to ? 'added to' : 'saved as'} the device profile <strong>{plan.data.profile.name}</strong>. Devices like {host.name} that you add later are offered these values too.
            </p>
            {watched.length > 0 && hosts.length > 0 && (
              <ul aria-label="Hosts" className="max-h-72 overflow-y-auto rounded-lg border border-line">
                {hosts.map((h) => {
                  const result = done.get(h.id)
                  return (
                    <li key={h.id} className="flex flex-wrap items-baseline gap-x-3 border-b border-line/60 px-3 py-2 last:border-0">
                      <label className="flex min-w-0 items-center gap-3 [overflow-wrap:anywhere]">
                        <input
                          type="checkbox"
                          checked={!without.has(h.id)}
                          disabled={at !== undefined}
                          onChange={() => {
                            const next = new Set(without)
                            if (!next.delete(h.id)) next.add(h.id)
                            setWithout(next)
                          }}
                          className="h-4 w-4 shrink-0 accent-brand"
                        />
                        {h.name}
                      </label>
                      <span role="status" className={result && !result.ok ? 'ml-auto text-crit' : 'ml-auto text-muted'}>
                        {result ? `${result.ok ? '✓' : '✕'} ${result.text}` : at === h.id ? 'Asking…' : ''}
                      </span>
                    </li>
                  )
                })}
              </ul>
            )}
            {total > hosts.length && <p className="text-muted">{total - hosts.length} more hosts are like it. They are offered these values on their own page.</p>}
          </>
        )}
        <FormError error={error} />
      </div>
    </Modal>
  )
}
