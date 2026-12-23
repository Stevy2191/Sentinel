import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { useCrumb } from '../app/crumb'
import { useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { RuleDialog } from '../rules/RuleDialog'
import { appliesTo, mayEditRules, moved, ruleMatches, setMatches, settingsText, useAllRules, useRuleSets, type Rule, type RuleSet } from '../rules/rules'
import { Time } from '../time/Time'
import { Button, Modal, cx } from '../ui'

/** Settings for many hosts at once: rule sets on the left, the picked one's
 * rules on the right. */
export function Rules() {
  const sets = useRuleSets()
  const all = useAllRules(sets.data ?? [])
  const [params] = useSearchParams()
  const [query, setQuery] = useState('')
  const q = query.trim()
  // While searching, sets show the rules that match, or all of them when the
  // set itself does.
  const shown = (s: RuleSet) => {
    const rules = all.rules?.get(s.key) ?? []
    return q === '' || setMatches(s, q) ? rules : rules.filter((r) => ruleMatches(r, q))
  }
  const listed = (sets.data ?? []).filter((s) => q === '' || setMatches(s, q) || shown(s).length > 0)
  const picked = listed.find((s) => s.key === params.get('set')) ?? listed[0]
  useCrumb(picked?.title, { label: 'Thresholds and settings', to: '/config/rules' })
  const error = sets.error ?? all.error
  return (
    <div className="flex min-h-full flex-col gap-4">
      <PageHeader
        title="Thresholds and settings"
        detail="Change settings for many hosts at once, by folder, tag or name"
        actions={
          <input type="search" aria-label="Find a rule or setting" placeholder="Find a rule or setting…" value={query} onChange={(e) => setQuery(e.target.value)} className="h-10 w-64 rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted/70" />
        }
      />
      {error ? (
        <ErrorState
          error={error}
          what="the rules"
          onRetry={() => {
            void sets.refetch()
            all.refetch()
          }}
        />
      ) : !sets.data || !all.rules ? (
        <div className="h-96 animate-pulse rounded-xl bg-surface" />
      ) : (
        <div className="grid flex-1 gap-4 lg:grid-cols-[minmax(14rem,18rem)_1fr]">
          <SetList sets={listed} picked={picked?.key} count={(s) => shown(s).length} />
          {picked ? (
            <SetRules key={picked.key} set={picked} rules={all.rules.get(picked.key) ?? []} shown={shown(picked)} />
          ) : (
            <p className="rounded-xl border border-line bg-surface p-5 text-sm text-muted">Nothing matches “{q}”.</p>
          )}
        </div>
      )}
    </div>
  )
}

function SetList({ sets, picked, count }: { sets: RuleSet[]; picked?: string; count: (s: RuleSet) => number }) {
  const topics = [...new Set(sets.map((s) => s.topic))]
  return (
    <nav aria-label="Rule sets" className="min-w-0 rounded-xl border border-line bg-surface p-3 text-sm">
      {topics.map((topic) => (
        <div key={topic} className="mb-3">
          <h2 className="px-3 py-1.5 text-xs font-semibold uppercase tracking-wide text-muted">{topic}</h2>
          <ul>
            {sets
              .filter((s) => s.topic === topic)
              .map((s) => (
                <li key={s.key}>
                  <Link to={`?set=${s.key}`} aria-current={s.key === picked || undefined} className={cx('block rounded-md px-3 py-1.5', s.key === picked ? 'bg-nav-active font-medium' : 'hover:bg-raised')}>
                    {s.title} <span className={cx('tabular-nums', s.key === picked ? 'text-fg/80' : 'text-muted')}>{count(s) || ''}</span>
                  </Link>
                </li>
              ))}
          </ul>
        </div>
      ))}
    </nav>
  )
}

function SetRules({ set, rules, shown }: { set: RuleSet; rules: Rule[]; shown: Rule[] }) {
  const mayEdit = mayEditRules(useMe())
  const client = useQueryClient()
  const [dialog, setDialog] = useState<{ rule?: Rule; remove?: boolean } | null>(null)
  const order = useMutation({
    mutationFn: (ids: number[]) => api<Rule[]>('PUT', `/rule-sets/${set.key}/order`, { ids }),
    onSuccess: (now) => client.setQueryData(['rule-sets', set.key, 'rules'], now),
    onError: () => client.invalidateQueries({ queryKey: ['rule-sets'] }),
  })
  const ids = rules.map((r) => r.id)
  const defaults = settingsText(Object.fromEntries(set.settings.map((s) => [s.key, s.default])))
  return (
    <section aria-labelledby="set-title" className="min-w-0 rounded-xl border border-line bg-surface">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 p-5 pb-3">
        <h2 id="set-title" className="text-lg font-semibold">
          {set.title}
        </h2>
        <p className="text-sm text-muted">{set.mode === 'merge' ? 'For each setting, the first rule that matches wins' : 'Only the first rule that matches counts'}</p>
        {mayEdit && (
          <Button variant="primary" className="ml-auto" onClick={() => setDialog({})}>
            + Rule
          </Button>
        )}
      </div>
      {order.error && (
        <div className="px-5 pb-3">
          <FormError error={order.error} />
        </div>
      )}
      {shown.length === 0 ? (
        <p className="border-t border-line px-5 py-4 text-sm">No rules yet. Hosts take these settings from their folder.</p>
      ) : (
        <div className="overflow-x-auto border-t border-line">
          <table className="w-full text-sm" aria-label={`Rules of ${set.title}`}>
            <thead className="text-left text-xs text-muted">
              <tr className="border-b border-line">
                <th className="w-10 py-2 pl-5 pr-2 font-medium">#</th>
                <th className="px-2 py-2 font-medium">Applies to</th>
                <th className="px-2 py-2 font-medium">Settings</th>
                <th className="px-2 py-2 font-medium">Matches</th>
                <th className="px-2 py-2 font-medium">Note</th>
                {mayEdit && (
                  <th className="py-2 pr-5">
                    <span className="sr-only">Change</span>
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {shown.map((r) => (
                <tr key={r.id} className="border-b border-line/60">
                  <td className="py-2.5 pl-5 pr-2 tabular-nums">{r.position + 1}</td>
                  <td className="min-w-52 px-2 py-2.5">
                    <AppliesTo rule={r} />
                  </td>
                  <td className="px-2 py-2.5">
                    {settingsText(r.settings).join(' · ')} <RuleState rule={r} />
                  </td>
                  <td className="whitespace-nowrap px-2 py-2.5">{r.matches === 1 ? '1 host' : `${r.matches.toLocaleString('en-US')} hosts`}</td>
                  <td className="max-w-56 break-words px-2 py-2.5 text-muted">{r.note}</td>
                  {mayEdit && (
                    <td className="whitespace-nowrap py-1.5 pr-5 text-right">
                      {shown.length === rules.length && rules.length > 1 && (
                        <>
                          <Button size="sm" variant="ghost" aria-label={`Move rule ${r.position + 1} up`} disabled={ids[0] === r.id || order.isPending} onClick={() => order.mutate(moved(ids, r.id, -1))}>
                            ↑
                          </Button>
                          <Button size="sm" variant="ghost" aria-label={`Move rule ${r.position + 1} down`} disabled={ids.at(-1) === r.id || order.isPending} onClick={() => order.mutate(moved(ids, r.id, 1))}>
                            ↓
                          </Button>
                        </>
                      )}
                      <Button size="sm" className="ml-1" aria-label={`Edit rule ${r.position + 1}`} onClick={() => setDialog({ rule: r })}>
                        Edit
                      </Button>
                      <Button size="sm" className="ml-2" aria-label={`Delete rule ${r.position + 1}`} onClick={() => setDialog({ rule: r, remove: true })}>
                        Delete
                      </Button>
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <p className="px-5 py-4 text-sm text-muted">Hosts that no rule matches use what their folder sets, or else the default: {defaults.join(' · ')}.</p>
      {dialog && !dialog.remove && <RuleDialog set={set} rule={dialog.rule} onClose={() => setDialog(null)} />}
      {dialog?.remove && dialog.rule && <DeleteRule rule={dialog.rule} onClose={() => setDialog(null)} />}
    </section>
  )
}

function AppliesTo({ rule }: { rule: Rule }) {
  const parts = appliesTo(rule)
  if (parts.length === 0) return <>Every host</>
  return (
    <>
      {parts.map((p, i) => (
        <span key={i}>
          {i > 0 && ', '}
          {i === 0 ? p.thing : p.thing.charAt(0).toLowerCase() + p.thing.slice(1)}{' '}
          {p.any.map((v, j) => (
            <span key={j}>
              {j > 0 && ' or '}
              <strong className={cx('font-semibold', p.thing === 'Host name' && 'break-words font-mono text-xs')}>{v}</strong>
            </span>
          ))}
        </span>
      ))}
    </>
  )
}

function RuleState({ rule }: { rule: Rule }) {
  const chip = 'inline-block whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-medium'
  if (!rule.enabled) return <span className={`${chip} bg-raised`}>off</span>
  if (rule.expired) return <span className={`${chip} bg-raised`}>expired</span>
  if (!rule.expires_at) return null
  return (
    <span className={`${chip} bg-warn/15 text-warn`}>
      expires <Time at={rule.expires_at} />
    </span>
  )
}

function DeleteRule({ rule, onClose }: { rule: Rule; onClose: () => void }) {
  const client = useQueryClient()
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/rules/${rule.id}`),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      size="sm"
      title={`Delete rule ${rule.position + 1}?`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate()}>
            Delete rule
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        <p>
          {rule.matches === 0 ? 'It matches no host now.' : `The ${rule.matches === 1 ? 'host' : `${rule.matches} hosts`} it matches will take these settings from the next rule or their folder.`} To keep it for later, turn it off instead.
        </p>
        <FormError error={remove.error} />
      </div>
    </Modal>
  )
}
