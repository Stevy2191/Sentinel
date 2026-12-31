import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useSearchParams } from 'react-router'
import { api, HeldError } from '../api/client'
import type { MenuIcon } from '../app/NavIcon'
import { PageHeader } from '../app/PageHeader'
import { SubMenu } from '../app/SubMenu'
import { useCrumb } from '../app/crumb'
import { useMe } from '../auth/session'
import { useCredentialNames } from '../credentials/credentials'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { RuleDialog } from '../rules/RuleDialog'
import { appliesTo, mayEditRules, moved, ruleMatches, setMatches, settingsText, useAllRules, useRuleSets, type Rule, type RuleSet } from '../rules/rules'
import { nextSort } from '../list/list-state'
import { Time } from '../time/Time'
import { Button, Table, cx, sortRows, type Column, type SortState } from '../ui'

/** Settings for many hosts at once: rule sets on the left, the picked one's
 * rules on the right. */
export function Rules() {
  const sets = useRuleSets()
  const all = useAllRules(sets.data ?? [])
  const names = useCredentialNames()
  const [params] = useSearchParams()
  const [query, setQuery] = useState('')
  const q = query.trim()
  // While searching, sets show the rules that match, or all of them when the
  // set itself does.
  const shown = (s: RuleSet) => {
    const rules = all.rules?.get(s.key) ?? []
    return q === '' || setMatches(s, q) ? rules : rules.filter((r) => ruleMatches(r, q, names))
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
          <input type="search" aria-label="Find a rule or setting" placeholder="Find a rule or setting…" value={query} onChange={(e) => setQuery(e.target.value)} className="h-10 w-64 max-md:w-full rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted/70" />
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
        <div className="grid flex-1 gap-4 lg:grid-cols-[auto_minmax(0,1fr)]">
          <SetList sets={listed} picked={picked?.key} count={(s) => shown(s).length} />
          {picked ? (
            <SetRules key={picked.key} set={picked} rules={all.rules.get(picked.key) ?? []} shown={shown(picked)} />
          ) : (
            <p className="rounded-lg light-edge bg-surface p-5 text-sm text-muted">Nothing matches “{q}”.</p>
          )}
        </div>
      )}
    </div>
  )
}

/** The order in which they count. */
const BY_ORDER: SortState = { key: 'order', dir: 'asc' }
const ICONS: Record<string, MenuIcon> = { Checking: 'checking', Thresholds: 'thresholds', Access: 'access' }

function SetList({ sets, picked, count }: { sets: RuleSet[]; picked?: string; count: (s: RuleSet) => number }) {
  const groups = [...new Set(sets.map((s) => s.topic))].map((topic) => ({
    name: topic,
    icon: ICONS[topic] ?? 'general',
    items: sets.filter((s) => s.topic === topic).map((s) => ({ key: s.key, name: s.title, to: `?set=${s.key}`, count: count(s) })),
  }))
  return <SubMenu label="Rule sets" groups={groups} current={picked} />
}

function SetRules({ set, rules, shown }: { set: RuleSet; rules: Rule[]; shown: Rule[] }) {
  const names = useCredentialNames()
  const mayEdit = mayEditRules(useMe())
  const client = useQueryClient()
  const [dialog, setDialog] = useState<{ rule?: Rule } | null>(null)
  const order = useMutation({
    mutationFn: (ids: number[]) => api<Rule[]>('PUT', `/rule-sets/${set.key}/order`, { ids }),
    onSuccess: (now) => client.setQueryData(['rule-sets', set.key, 'rules'], now),
    onError: () => client.invalidateQueries({ queryKey: ['rule-sets'] }),
  })
  // It opens the review, which says what it does to which hosts.
  const remove = useMutation({ mutationFn: (id: number) => api('DELETE', `/rules/${id}`, undefined, undefined, 'now') })
  const [sort, setSort] = useState<SortState>(BY_ORDER)
  const ids = rules.map((r) => r.id)
  // Up and down mean something only in the order that counts.
  const movable = shown.length === rules.length && rules.length > 1 && sort.key === 'order' && sort.dir === 'asc'
  const columns: Column<Rule>[] = [
    { key: 'order', header: '#', width: 'w-10', phone: 'small', sortValue: (r) => r.position, render: (r) => <span className="tabular-nums">{r.position + 1}</span> },
    {
      key: 'applies',
      header: 'Applies to',
      phone: 'title',
      sortValue: (r) => appliesTo(r).map((p) => `${p.thing} ${p.any.join(' ')}`).join(', '),
      render: (r) => (
        <div className="min-w-52">
          <AppliesTo rule={r} />
        </div>
      ),
    },
    {
      key: 'settings',
      header: 'Settings',
      sortValue: (r) => settingsText(r.settings, names).join(' · '),
      render: (r) => (
        <>
          {settingsText(r.settings, names).join(' · ')} <RuleState rule={r} />
        </>
      ),
    },
    { key: 'matches', header: 'Matches', sortValue: (r) => r.matches, render: (r) => <span className="whitespace-nowrap">{r.matches === 1 ? '1 host' : `${r.matches.toLocaleString('en-US')} hosts`}</span> },
    { key: 'note', header: 'Note', sortValue: (r) => r.note || null, render: (r) => <span className="block max-w-56 break-words text-muted">{r.note}</span> },
    ...(mayEdit
      ? [
          {
            key: 'edit',
            header: '',
            align: 'right' as const,
            render: (r: Rule) => (
              <span className="whitespace-nowrap">
                {movable && (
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
                <Button size="sm" className="ml-2" aria-label={`Delete rule ${r.position + 1}`} busy={remove.isPending && remove.variables === r.id} onClick={() => remove.mutate(r.id)}>
                  Delete
                </Button>
              </span>
            ),
          },
        ]
      : []),
  ]
  const by = columns.find((c) => c.key === sort.key)?.sortValue
  const sorted = by ? sortRows(shown, by, sort.dir) : shown
  const defaults = set.settings.every((s) => s.default === null) ? ['As the device’s profile says'] : settingsText(Object.fromEntries(set.settings.map((s) => [s.key, s.default])))
  return (
    <section aria-labelledby="set-title" className="min-w-0 rounded-lg light-edge bg-surface">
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
      {(order.error ?? (remove.error instanceof HeldError ? null : remove.error)) && (
        <div className="px-5 pb-3">
          <FormError error={order.error ?? remove.error} />
        </div>
      )}
      {shown.length === 0 ? (
        <p className="border-t border-line px-5 py-4 text-sm">No rules yet. Hosts take these settings from their folder.</p>
      ) : (
        <div className="border-t border-line">
          <Table label={`Rules of ${set.title}`} columns={columns} rows={sorted} rowKey={(r) => String(r.id)} order={{ sort, onSort: (to) => setSort(to ?? BY_ORDER), onHeader: (key) => setSort(nextSort(sort, key, BY_ORDER) ?? BY_ORDER) }} />
        </div>
      )}
      <p className="px-5 py-4 text-sm text-muted">Hosts that no rule matches use what their folder sets, or else the default: {defaults.join(' · ')}.</p>
      {dialog && <RuleDialog set={set} rule={dialog.rule} onClose={() => setDialog(null)} />}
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
  const chip = 'inline-block whitespace-nowrap rounded px-2 py-0.5 text-[13px] font-medium'
  if (!rule.enabled) return <span className={`${chip} bg-raised`}>off</span>
  if (rule.expired) return <span className={`${chip} bg-raised`}>expired</span>
  if (!rule.expires_at) return null
  return (
    <span className={`${chip} bg-warn/15 text-warn`}>
      expires <Time at={rule.expires_at} />
    </span>
  )
}
