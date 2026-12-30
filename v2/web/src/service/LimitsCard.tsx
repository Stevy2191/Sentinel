import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { fileRows } from '../agents/files'
import { jobRows } from '../agents/jobs'
import { logRows } from '../agents/logs'
import { programRows } from '../agents/programs'
import { api } from '../api/client'
import { sourceText, type RuleSetExplain } from '../host/settings-source'
import { settingName, settingText } from '../inventory/settings'
import { Card } from '../ui'
import { applies, isFile, isJob, isLog, isProgram, kindDef, paramText, paramsToDraft } from './kinds'
import type { Service } from './service'

const TIMING = ['check.interval_seconds', 'check.retry_interval_seconds', 'check.max_attempts']

/** How the check decides, and where each value comes from. */
export function LimitsCard({ service }: { service: Service }) {
  const def = kindDef(service.kind, service.params)
  const sets = useQuery({
    queryKey: ['host', service.host_id, 'rules', service.id],
    queryFn: ({ signal }) => api<RuleSetExplain[]>('GET', `/hosts/${service.host_id}/rules?service_id=${service.id}`, undefined, signal),
    // A push check runs when its job does.
    enabled: service.kind !== 'push',
  })
  const draft = def ? paramsToDraft(def, service.params) : {}
  // Limits always; other settings when they were set, or the check needs them.
  const own = def?.fields.filter((f) => applies(def, draft, f.when) && (f.limit || f.required || !f.advanced || service.params[f.key] !== undefined)) ?? []
  const timing = sets.data?.flatMap((s) => s.settings).filter((s) => (service.kind === 'self' ? s.key === 'check.max_attempts' : TIMING.includes(s.key))) ?? []
  const levels = sets.data?.flatMap((s) => s.settings).filter((s) => s.key.startsWith('levels.')) ?? []
  const row = (key: string, label: string, value: string, from: string) => (
    <tr key={key} className="border-b border-line/60 last:border-0">
      <th scope="row" className="py-2 pr-3 text-left align-top font-normal text-muted">
        {label}
      </th>
      <td className="break-all py-2 pr-3 align-top font-medium">{value}</td>
      <td className="py-2 align-top text-muted">{from}</td>
    </tr>
  )
  return (
    <Card title="Thresholds and where they come from">
      <table className="w-full text-sm" aria-label="Thresholds">
        <tbody>
          {own.map((f) => {
            const { text, own: set } = paramText(f, service.params)
            return row(f.key, f.label, text, set ? (service.kind === 'date' ? 'The custom field' : 'Set on this service') : f.standard === undefined ? 'Not set' : `Default for ${def?.name}`)
          })}
          {(isFile(service) ? fileRows(service.params) : isJob(service) ? jobRows(service.params) : isProgram(service) ? programRows(service.params) : isLog(service) ? logRows(service.params) : []).map(([label, value]) => row(label, label, value, 'Set on this service'))}
          {levels.map((s) => row(s.key, settingName(s.key), s.value === null ? 'Measured only, never a problem' : settingText(s.key, s.value), s.value === null ? 'Not set' : sourceText(s.source, sets.data)))}
          {timing.map((s) =>
            service.kind === 'date' && s.key === 'check.interval_seconds' && Number(s.value) < 3600
              ? row(s.key, settingName(s.key), '1 h', 'Days do not change more often')
              : service.kind === 'latency' && s.key !== 'check.max_attempts'
              ? row(s.key, settingName(s.key), '1 min', 'A run is the pings of a minute')
              : service.kind === 'vendor' && s.key === 'check.interval_seconds' && Number(s.value) < 120
              ? row(s.key, settingName(s.key), '2 min', 'Status pages are not asked more often')
              : service.kind === 'domain' && s.key === 'check.interval_seconds' && Number(s.value) < 43_200
              ? row(s.key, settingName(s.key), '12 h', 'Registries allow no more')
              : row(s.key, settingName(s.key), settingText(s.key, s.value), sourceText(s.source, sets.data)),
          )}
        </tbody>
      </table>
      {service.kind !== 'push' && (
        <p className="mt-3 text-sm">
          <Link to={`/hosts/${service.host_id}?tab=settings`} className="text-brand hover:underline">
            Why these values? See the host’s settings
          </Link>
        </p>
      )}
    </Card>
  )
}
