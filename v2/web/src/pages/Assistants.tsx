import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { activityText, ASSISTANTS_KEY, useActivity, useAssistants, useProposals, type Proposal } from '../assistants/assistants'
import { AssistantList } from '../assistants/AssistantList'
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
            <Button variant={s.enabled ? 'secondary' : 'primary'} busy={change.isPending} onClick={() => change.mutate({ 'assistants.enabled': !s.enabled })}>
              {s.enabled ? 'Turn off' : 'Turn on'}
            </Button>
            {s.enabled && (
              <Button variant="primary" onClick={() => setConnecting(true)}>
                + Connect
              </Button>
            )}
          </>
        }
      />
      <FormError error={change.error} />
      {s.enabled && <Waiting />}
      {s.enabled && <AssistantList assistants={s.assistants} address={address} />}
      <div className="grid gap-5 lg:grid-cols-2">
        <MayDo />
        <Activity address={s.enabled ? address : null} />
      </div>
      {connecting && <Connect address={address} internet={s.internet_address} onClose={() => setConnecting(false)} />}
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
    <section aria-labelledby="waiting" className="rounded-lg light-edge bg-surface">
      <h2 id="waiting" className="px-5 py-4 text-lg font-semibold">
        Waiting for your yes
      </h2>
      {failed && (
        <p role="alert" className="border-t border-line bg-crit/10 px-5 py-3 text-sm">
          Plan {failed.id}, “{failed.title}”, stopped at step {failed.outcome.length}: {broke?.message} {failed.outcome.length > 1 && 'The steps before it are done.'}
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

const MAY_DO = [
  ['Look', 'Hosts, problems, graphs, maps, settings', 'Yes', 'Yes'],
  ['Test', 'Ping, traceroute, ports, one SNMP value', 'No', 'Yes'],
  ['Change', 'Hosts, checks, thresholds, tags, alerts, comments', 'No', 'After your yes'],
  ['Delete, accounts, passwords, backups', 'It explains how', 'No', 'No'],
] as const

function MayDo() {
  return (
    <Card title="What it may do">
      <table className="w-full text-sm">
        <thead className="text-left text-xs text-muted">
          <tr>
            <th className="py-2 pr-3">
              <span className="sr-only">What</span>
            </th>
            <th className="py-2 pr-3 font-medium">Only look</th>
            <th className="py-2 font-medium">Look, test and propose</th>
          </tr>
        </thead>
        <tbody>
          {MAY_DO.map(([what, such, look, propose]) => (
            <tr key={what} className="border-t border-line/60 align-top">
              <th scope="row" className="py-2.5 pr-3 text-left font-medium">
                {what}
                <span className="block text-xs font-normal text-muted">{such}</span>
              </th>
              <td className="py-2.5 pr-3">{look}</td>
              <td className="py-2.5">{propose}</td>
            </tr>
          ))}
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
