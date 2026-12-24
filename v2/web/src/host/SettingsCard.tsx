import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { useCredentialNames } from '../credentials/credentials'
import { SettingDialog } from '../inventory/SettingDialog'
import { SETTINGS, isEditable, settingName, settingText } from '../inventory/settings'
import { Button, Card } from '../ui'
import { settingFits, type HostKind } from './host-kinds'
import { sourceText, type RuleSetExplain } from './settings-source'

/** Every setting the host takes from somewhere: its value, from where, and
 * why ("Rule explain"). Only those that fit what the host is. */
export function SettingsCard({ host, kind }: { host: number; kind: HostKind }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const names = useCredentialNames()
  const [editing, setEditing] = useState<string | null>(null)
  const sets = useQuery({ queryKey: ['host', host, 'rules'], queryFn: ({ signal }) => api<RuleSetExplain[]>('GET', `/hosts/${host}/rules`, undefined, signal) })
  const settings = sets.data?.flatMap((s) => s.settings).filter((s) => isEditable(s.key) && settingFits(kind, s.key)) ?? []
  const def = SETTINGS.find((s) => s.key === editing)
  const current = settings.find((s) => s.key === editing)
  return (
    <Card title="Settings" detail="and where each value comes from">
      {sets.isPending ? (
        <div className="h-32 animate-pulse rounded bg-raised" />
      ) : sets.isError ? (
        <p className="text-sm text-muted">They could not be loaded: {sets.error.message}</p>
      ) : (
        <>
          <div className="overflow-x-auto">
            <table className="w-full text-sm" aria-label="Settings">
              <thead className="text-left text-xs text-muted">
                <tr className="border-b border-line">
                  <th className="py-2 pr-3 font-medium">Setting</th>
                  <th className="py-2 pr-3 font-medium">Value</th>
                  <th className="py-2 pr-3 font-medium">Comes from</th>
                  {mayEdit && <th className="w-20 py-2"><span className="sr-only">Change</span></th>}
                </tr>
              </thead>
              <tbody>
                {settings.map((s) => (
                  <tr key={s.key} className="border-b border-line/60 last:border-0">
                    <td className="py-2 pr-3">{settingName(s.key)}</td>
                    <td className="break-all py-2 pr-3 font-medium tabular-nums">{settingText(s.key, s.value, names)}</td>
                    <td className="py-2 pr-3 text-muted">{sourceText(s.source, sets.data)}</td>
                    {mayEdit && (
                      <td className="py-1.5 text-right">
                        {SETTINGS.some((d) => d.key === s.key) && (
                          <Button size="sm" variant="ghost" aria-label={`Change ${settingName(s.key)}`} onClick={() => setEditing(s.key)}>
                            Change
                          </Button>
                        )}
                      </td>
                    )}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <RulesChecked sets={sets.data} />
        </>
      )}
      {def && current && (
        <SettingDialog
          of={{ host }}
          description="For this host only. Rules and folders set it for many at once."
          def={def}
          value={current.value}
          here={current.source.kind === 'host'}
          onClose={() => setEditing(null)}
        />
      )}
    </Card>
  )
}

/** Which rules matched, and why the others did not. */
function RulesChecked({ sets }: { sets: RuleSetExplain[] }) {
  return (
    <details className="mt-4 text-sm">
      <summary className="cursor-pointer text-brand">Why these values?</summary>
      <p className="mt-3 text-muted">
        A value set on the host wins. Then the first rule that matches it, then its folder and the folders above, then the default. These rules were looked at:
      </p>
      <div className="mt-3 space-y-3">
        {sets.map((set) => (
          <div key={set.rule_set}>
            <h3 className="font-medium">{set.title}</h3>
            {set.rules.length === 0 ? (
              <p className="text-muted">No rules.</p>
            ) : (
              <ul className="mt-1 space-y-1">
                {set.rules.map((r) => (
                  <li key={r.rule_id}>
                    <span aria-hidden className={r.matched ? 'text-ok' : 'text-muted'}>
                      {r.matched ? '✓' : '–'}
                    </span>{' '}
                    Rule {r.position + 1}{' '}
                    <span className="text-muted">
                      {!r.matched
                        ? `does not match: ${r.reason ?? 'no reason given'}`
                        : r.gives.length > 0
                          ? `matches and gives ${r.gives.map(settingName).join(', ')}`
                          : 'matches, but an earlier rule gave its settings'}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        ))}
      </div>
    </details>
  )
}
