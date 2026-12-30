import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useMe } from '../auth/session'
import { PageHeader } from '../app/PageHeader'
import { activityText, ASSISTANTS_KEY, useActivity, useAssistants, useProposals, type Assistants as State, type Proposal } from '../assistants/assistants'
import { Connect } from '../assistants/Connect'
import { ProposalCard } from '../assistants/ProposalCard'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Time } from '../time/Time'
import { Button, Card, ScrollBox, STICKY_HEAD, useToast } from '../ui'
import { Chip } from '../ui/Chip'
import { copyText } from '../ui/copy'

/** Claude and other AI assistants: what they may do, and what waits for a yes. */
export function Assistants() {
  const state = useAssistants()
  const admin = useMe().access.admin
  const client = useQueryClient()
  const [connecting, setConnecting] = useState(false)
  const change = useMutation({
    mutationFn: (changes: Record<string, unknown>) => api('PUT', '/settings', { changes }),
    onSuccess: () => client.invalidateQueries({ queryKey: ASSISTANTS_KEY }),
  })
  if (!state.data) return state.isError ? <ErrorState error={state.error} what="the assistants" onRetry={() => void state.refetch()} /> : <Loading />
  const s = state.data
  // Until Sentinel is told its address, the one it is open at.
  const address = s.address ?? `${location.origin}/mcp`
  return (
    <div className="space-y-5">
      <PageHeader
        title="AI assistants"
        detail={<Chip kind={s.enabled ? 'ok' : 'plain'}>{s.enabled ? 'On' : 'Off'}</Chip>}
        actions={
          <>
            {admin && (
              <Button variant={s.enabled ? 'secondary' : 'primary'} busy={change.isPending} onClick={() => change.mutate({ 'assistants.enabled': !s.enabled })}>
                {s.enabled ? 'Turn off' : 'Turn on'}
              </Button>
            )}
            {s.enabled && s.may_connect && (
              <Button variant="primary" onClick={() => setConnecting(true)}>
                + Connect
              </Button>
            )}
          </>
        }
      />
      <FormError error={change.error} />
      {s.enabled && <Waiting />}
      <div className="grid gap-5 lg:grid-cols-2">
        <MayDo state={s} onSmall={admin ? (allow) => change.mutate({ 'assistants.small_actions': allow ? 'allow' : 'ask' }) : undefined} />
        <Activity address={s.enabled ? address : null} />
      </div>
      {connecting && <Connect address={address} onClose={() => setConnecting(false)} />}
    </div>
  )
}

function Waiting() {
  const proposals = useProposals()
  const toast = useToast()
  const [failed, setFailed] = useState<Proposal>()
  const decided = (p: Proposal) => {
    setFailed(p.state === 'failed' ? p : undefined)
    if (p.state === 'done') toast.push({ kind: 'success', title: p.outcome.some((o) => o.held) ? 'It waits under Review changes' : `Done: ${p.title}` })
  }
  const broke = failed?.outcome.find((o) => !o.ok)
  return (
    <section aria-labelledby="waiting" className="rounded-xl border border-line bg-surface">
      <h2 id="waiting" className="px-5 py-4 text-lg font-semibold">
        Waiting for your yes
      </h2>
      {failed && (
        <p role="alert" className="border-t border-line bg-crit/10 px-5 py-3 text-sm">
          “{failed.title}” stopped at step {failed.outcome.length}: {broke?.message} {failed.outcome.length > 1 && 'The steps before it are done.'}
        </p>
      )}
      {proposals.isError && !proposals.data ? (
        <ErrorState error={proposals.error} what="what waits" onRetry={() => void proposals.refetch()} />
      ) : proposals.data?.length === 0 ? (
        <p className="border-t border-line px-5 py-4 text-sm text-muted">Nothing waits.</p>
      ) : (
        <div className="border-t border-line">{proposals.data?.map((p) => <ProposalCard key={p.id} proposal={p} onDecided={decided} />)}</div>
      )}
    </section>
  )
}

const ALWAYS = [
  ['Look', 'Hosts, problems, graphs, maps, settings', 'By itself'],
  ['Test', 'Ping, traceroute, ports, one SNMP value', 'By itself'],
] as const
const NEVER = ['Only you', 'Deleting, accounts, passwords and keys, backups', 'It explains how'] as const

function MayDo({ state, onSmall }: { state: State; onSmall?: (allow: boolean) => void }) {
  const row = (what: string, such: string, how: React.ReactNode) => (
    <tr key={what} className="border-t border-line/60 align-top">
      <th scope="row" className="py-2.5 pr-3 text-left font-medium">
        {what}
        <span className="block text-xs font-normal text-muted">{such}</span>
      </th>
      <td className="w-44 py-2.5">{how}</td>
    </tr>
  )
  const small = state.small_actions
  return (
    <Card title="What it may do">
      <table className="w-full text-sm">
        <tbody>
          {ALWAYS.map(([a, b, c]) => row(a, b, c))}
          {row(
            'Small actions',
            'Acknowledge, comment, check now',
            onSmall ? (
              <select
                aria-label="Small actions"
                className="w-full rounded-md border border-line bg-bg px-2 py-1"
                value={small ? 'allow' : 'ask'}
                onChange={(e) => onSmall(e.target.value === 'allow')}
              >
                <option value="ask">Asks you first</option>
                <option value="allow">By itself</option>
              </select>
            ) : small ? 'By itself' : 'Asks you first',
          )}
          {row('Changes', 'Add hosts and checks, thresholds, tags, alerts', 'Asks you first')}
          {row(...NEVER)}
        </tbody>
      </table>
    </Card>
  )
}

function Activity({ address }: { address: string | null }) {
  const activity = useActivity()
  return (
    <Card
      title="Recent activity"
      className="flex flex-col"
      actions={
        address && (
          <button type="button" className="font-mono text-xs text-brand hover:underline" title="Copy the address for assistants" onClick={() => void copyText(address)}>
            {address}
          </button>
        )
      }
    >
      {activity.data?.length === 0 ? (
        <p className="text-sm text-muted">Nothing yet.</p>
      ) : (
        <ScrollBox label="Recent activity" fill>
          <table className="w-full text-sm">
            <thead className={`text-left text-xs text-muted ${STICKY_HEAD}`}>
              <tr>
                <th className="py-2 pr-3 font-medium">When</th>
                <th className="py-2 pr-3 font-medium">Assistant</th>
                <th className="py-2 font-medium">What</th>
              </tr>
            </thead>
            <tbody>
              {activity.data?.map((a) => (
                <tr key={a.seq} className="border-t border-line/60 align-top">
                  <td className="whitespace-nowrap py-2 pr-3 text-muted">
                    <Time at={a.at} style="relative" />
                  </td>
                  <td className="py-2 pr-3 [overflow-wrap:anywhere]">{a.app}</td>
                  <td className="py-2 [overflow-wrap:anywhere]">
                    {activityText(a)}: <span className="text-muted">{a.about}</span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </ScrollBox>
      )}
    </Card>
  )
}
