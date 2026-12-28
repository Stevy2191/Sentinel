import { useMutation } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { FormError } from '../feedback/FormError'
import { MibCard } from '../snmp/MibCard'
import { StepCard } from '../snmp/StepCard'
import { TrapsCard } from '../snmp/TrapsCard'
import { ValuesCard } from '../snmp/ValuesCard'
import type { ProfileDetail } from '../profiles/profiles'
import type { MibLook } from '../snmp/checks'
import { modulesToAsk, useMibs, useSnmpHosts } from '../snmp/mibs'
import { Button, Select, buttonClass } from '../ui'

/** Checks for what no device profile knows, out of a vendor's MIB file. */
export function SnmpChecks() {
  const [params, setParams] = useSearchParams()
  const library = useMibs()
  const hosts = useSnmpHosts()
  const modules = modulesToAsk(library.data)
  const wanted = params.get('mib') ?? ''
  const module = modules.includes(wanted) ? wanted : (modules[0] ?? '')
  const host = hosts.find((h) => String(h.id) === params.get('host'))
  const look = useMutation({ 
    mutationFn: async (at: { host_id: number; module: string }) => {
      const found = await api<MibLook>('POST', '/snmp-checks/look', at)
      // Without it, a value that is watched already is only noticed later.
      const profile = found.profile && (await api<ProfileDetail>('GET', `/device-profiles/${found.profile.id}`).catch(() => null))
      return { ...found, has: profile }
    },
  })
  const set = (key: 'host' | 'mib', value: string) => {
    const next = new URLSearchParams(params)
    next.set(key, value)
    next.delete('find')
    setParams(next, { replace: true, flushSync: true })
    look.reset()
  }
  return (
    <div className="flex min-h-full flex-col gap-4 xl:h-full">
      <PageHeader
        title="Custom SNMP checks"
        detail="For what the device profiles do not cover"
        actions={
          <Link to="/config/snmp-checks/tree" className={buttonClass('secondary')}>
            Advanced: browse the full tree
          </Link>
        }
      />
      <div className="grid gap-5 lg:grid-cols-3">
        <MibCard files={library.data?.files ?? []} onAdded={(m) => set('mib', m)} />
        <StepCard step={2} title="Pick a device">
          <div className="grid grid-cols-[2fr_3fr] gap-3">
            <Select label="Device" value={host ? String(host.id) : ''} onChange={(e) => set('host', e.target.value)} options={[...(host ? [] : [{ value: '', label: 'Choose…' }]), ...hosts.map((h) => ({ value: String(h.id), label: h.name }))]} />
            <Select label="MIB" value={module} onChange={(e) => set('mib', e.target.value)} options={modules.map((m) => ({ value: m, label: m }))} />
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <Button disabled={!host || !module} busy={look.isPending} onClick={() => host && look.mutate({ host_id: host.id, module })}>
              Ask what it answers
            </Button>
            <p role="status" className={look.data && !look.data.ok ? 'text-crit' : 'text-muted'}>
              {look.isPending ? 'This can take up to 45 seconds.' : look.data?.message}
            </p>
          </div>
          <FormError error={look.error} />
        </StepCard>
        <StepCard step={3} title="Check what to monitor">
          <p className="text-muted">Recommended values are checked already. Each checked value becomes a service on every device of the same model that you choose. It is saved in the device profile, so new devices of the model are offered it too.</p>
        </StepCard>
      </div>
      {host && look.data ? (
        <div className="grid min-h-0 flex-1 gap-5 xl:grid-cols-[minmax(0,1fr)_auto]">
          <ValuesCard key={look.submittedAt} host={host} look={look.data} profile={look.data.has} find={params.get('find') ?? ''} />
          <TrapsCard module={module} />
        </div>
      ) : (
        <div className="grid min-h-40 flex-1 place-items-center rounded-xl border border-line bg-surface p-6 text-sm text-muted">What the device answers shows here.</div>
      )}
    </div>
  )
}
