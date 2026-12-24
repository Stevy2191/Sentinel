import { useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { ConditionLine } from '../alerts/ConditionLine'
import { andUp } from '../alerts/media'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { PageHeader } from '../app/PageHeader'
import { useStepUp } from '../auth/step-up'
import { Confirm } from '../feedback/Confirm'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import type { Severity } from '../host/host'
import { WORST_FIRST } from '../problems/problems'
import { ConnectDialog } from '../tickets/ConnectDialog'
import { DESK, deskInput, deskState, fieldsText, newRoute, NOWHERE, useDesk, useDeskList, type Desk, type DeskSettings } from '../tickets/desk'
import { PlaceFields } from '../tickets/PlaceFields'
import { TicketFields } from '../tickets/TicketFields'
import { Button, Card, Checkbox, Select, TextInput, useToast } from '../ui'
import { Chip } from '../ui/Chip'

/** The connection to Zoho Desk and the rules for its tickets. */
export function ZohoDesk() {
  const desk = useDesk()
  const [connecting, setConnecting] = useState(false)
  const d = desk.data
  const state = d && deskState(d)
  return (
    <div className="space-y-5">
      <PageHeader title="Zoho Desk" />
      {desk.isError && !d && <ErrorState error={desk.error} what="the service desk" onRetry={() => void desk.refetch()} />}
      {d && state && (
        <>
          <Card
            title="Connection"
            actions={
              <div className="flex flex-wrap gap-2">
                {d.connected && <Disconnect />}
                <Button size="sm" variant={d.connected ? 'secondary' : 'primary'} onClick={() => setConnecting(true)}>
                  {d.connected ? 'Connect again' : 'Connect'}
                </Button>
              </div>
            }
          >
            <p className="text-sm">
              <Chip kind={state.kind}>
                {state.icon} {state.word}
              </Chip>{' '}
              {d.not_ready ?? d.last_error}
            </p>
          </Card>
          {/* Another sign-in can bring another organization. */}
          {d.connected && <Rules key={d.client_id} desk={d} />}
          {connecting && <ConnectDialog desk={d} onClose={() => setConnecting(false)} />}
        </>
      )}
    </div>
  )
}

function Disconnect() {
  const client = useQueryClient()
  const guard = useStepUp()
  const [asking, setAsking] = useState(false)
  const drop = useMutation({
    mutationFn: () => guard(() => api('DELETE', '/ticketing')),
    onSuccess: async () => {
      setAsking(false)
      await client.invalidateQueries({ queryKey: DESK })
    },
  })
  return (
    <>
      <Button size="sm" onClick={() => setAsking(true)}>
        Disconnect…
      </Button>
      {asking && (
        <Confirm title="Disconnect Zoho Desk?" action="Disconnect" busy={drop.isPending} error={drop.error} onConfirm={() => drop.mutate()} onClose={() => setAsking(false)}>
          Open tickets stay as they are, and Sentinel no longer adds to them or closes them.
        </Confirm>
      )}
    </>
  )
}

type Draft = Omit<DeskSettings, 'routes'> & { routes: Array<{ key: number; value: DeskSettings['routes'][number] }> }
const toDraft = (d: DeskSettings): Draft => ({ ...deskInput(d), routes: d.routes.map((value, key) => ({ key, value })) })
const fromDraft = (d: Draft): DeskSettings => ({ ...d, routes: d.routes.map((r) => r.value) })

function Rules({ desk }: { desk: Desk }) {
  const client = useQueryClient()
  const toast = useToast()
  const guard = useStepUp()
  const next = useRef(1000)
  const [first, setFirst] = useState(() => JSON.stringify(deskInput(desk)))
  const [draft, setDraft] = useState(() => toDraft(desk))
  const set = (part: Partial<Draft>) => setDraft((d) => ({ ...d, ...part }))
  const body = fromDraft(draft)
  const dirty = JSON.stringify(body) !== first
  const organizations = useDeskList('organizations')
  const orgs = organizations.data ?? []
  const save = useMutation({
    mutationFn: () => guard(() => api<Desk>('PUT', '/ticketing', body)),
    onSuccess: async (saved) => {
      setFirst(JSON.stringify(deskInput(saved)))
      setDraft(toDraft(saved))
      toast.push({ kind: 'success', title: 'Saved' })
      await client.invalidateQueries({ queryKey: DESK })
    },
  })
  const error = (field: string) => fieldError(save.error, field)
  const move = (i: number) => {
    const routes = [...draft.routes]
    const [r] = routes.splice(i, 1)
    if (r) routes.splice(i - 1, 0, r)
    set({ routes })
  }
  return (
    <form
      aria-label="Tickets"
      className="space-y-5"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <Card
        title="Who gets a ticket"
        actions={
          <Button size="sm" onClick={() => set({ routes: [...draft.routes, { key: next.current++, value: newRoute() }] })}>
            + Rule
          </Button>
        }
      >
        <ol className="divide-y divide-line/60 text-sm">
          {draft.routes.map(({ key, value }, i) => (
            <li key={key} aria-label={`Rule ${i + 1}`} className="py-2">
              <ul>
                <ConditionLine
                  index={i}
                  value={value.when}
                  onChange={(when) => set({ routes: draft.routes.map((r) => (r.key === key ? { key, value: { ...value, when } } : r)) })}
                  onRemove={() => set({ routes: draft.routes.filter((r) => r.key !== key) })}
                />
              </ul>
              <div className="flex flex-wrap items-center gap-2 pl-9">
                goes to
                <PlaceFields value={value.to} onChange={(to) => set({ routes: draft.routes.map((r) => (r.key === key ? { key, value: { ...value, to } } : r)) })} />
                {i > 0 && (
                  <Button size="sm" variant="ghost" className="ml-auto" aria-label={`Move rule ${i + 1} up`} onClick={() => move(i)}>
                    ↑
                  </Button>
                )}
              </div>
            </li>
          ))}
          <li className="flex flex-wrap items-center gap-2 py-3">
            {draft.routes.length > 0 ? 'Everything else goes to' : 'Every ticket goes to'}
            <PlaceFields value={draft.otherwise ?? NOWHERE} onChange={(otherwise) => set({ otherwise })} />
          </li>
          <li aria-label="On every ticket" className="flex flex-wrap items-center gap-2 py-3">
            Filled in on every ticket
            <TicketFields department={draft.otherwise?.department.id ?? ''} value={draft.fields} onChange={(fields) => set({ fields })} none="Nothing" />
          </li>
        </ol>
        {(error('routes') ?? error('otherwise') ?? error('fields')) && (
          <p role="alert" className="text-sm text-crit">
            {error('routes') ?? error('otherwise') ?? error('fields')}
          </p>
        )}
      </Card>

      <Card title="When it is over">
        <div className="grid gap-4 sm:grid-cols-2">
          <Select
            label="Wait for the fix"
            value={draft.wait_from ?? ''}
            onChange={(e) => set({ wait_from: (e.target.value || null) as Severity | null })}
            options={[...WORST_FIRST.map((s) => ({ value: s.value, label: andUp(s.value) })), { value: '', label: 'Never' }]}
            help="These tickets stay open until someone says what fixed it. The others close by themselves."
            error={error('wait_from')}
          />
          <TextInput
            label="Reopen when it happens again within (hours)"
            type="number"
            min={0}
            max={744}
            required
            value={Number.isNaN(draft.reuse_hours) ? '' : draft.reuse_hours}
            onChange={(e) => set({ reuse_hours: e.target.valueAsNumber })}
            help="0: it gets a new ticket."
            error={error('reuse_hours')}
          />
        </div>
      </Card>

      <Card title="At Zoho">
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput label="Contact email" type="email" required maxLength={255} value={draft.contact_email} onChange={(e) => set({ contact_email: e.target.value })} help="Tickets are filed under this contact. Zoho makes it if it is new." error={error('contact_email')} />
          {(orgs.length > 1 || (organizations.isSuccess && !draft.organization)) && (
            <Select
              label="Organization"
              value={draft.organization?.id ?? ''}
              onChange={(e) => set({ organization: orgs.find((o) => o.id === e.target.value) ?? null })}
              options={[{ value: '', label: 'The account’s own' }, ...orgs.map((o) => ({ value: o.id, label: o.name }))]}
              error={error('organization')}
            />
          )}
          <TextInput label="Name of the open status" required maxLength={100} value={draft.open_status} onChange={(e) => set({ open_status: e.target.value })} error={error('open_status')} />
          <TextInput label="Name of the closed status" required maxLength={100} value={draft.closed_status} onChange={(e) => set({ closed_status: e.target.value })} error={error('closed_status')} />
        </div>
      </Card>

      <FormError error={save.error} shown={['routes', 'otherwise', 'fields', 'wait_from', 'reuse_hours', 'contact_email', 'organization', 'open_status', 'closed_status']} />
      <div className="flex flex-wrap items-center gap-3">
        <Checkbox label="Enabled" checked={draft.enabled} onChange={(e) => set({ enabled: e.target.checked })} />
        <Button variant="primary" type="submit" busy={save.isPending} disabled={!dirty}>
          Save
        </Button>
        <TestTicket ready={!dirty && !desk.not_ready} routes={body.routes} />
        {/* Nothing opens a ticket by itself before an action says so. */}
        <Link to="/alerting/actions" className="ml-auto text-sm text-brand hover:underline">
          Which problems get a ticket: Actions
        </Link>
      </div>
      <UnsavedGuard dirty={dirty} />
    </form>
  )
}

function TestTicket({ ready, routes }: { ready: boolean; routes: DeskSettings['routes'] }) {
  const guard = useStepUp()
  const [asking, setAsking] = useState(false)
  const [rule, setRule] = useState('')
  const to = routes[Number(rule || NaN)]?.to
  const test = useMutation({ mutationFn: () => guard(() => api<{ number: string; url: string | null }>('POST', '/ticketing/test', to ? { to } : {})), onSuccess: () => setAsking(false) })
  return (
    <>
      <Button disabled={!ready} title={ready ? undefined : 'Finish and save the settings first'} onClick={() => setAsking(true)}>
        Send a test ticket…
      </Button>
      {test.data && (
        <span role="status" className="text-sm">
          ✓ Opened and closed{' '}
          {test.data.url ? (
            <a href={test.data.url} target="_blank" rel="noopener noreferrer" className="text-brand hover:underline">
              ticket {test.data.number} <span aria-hidden>↗</span>
            </a>
          ) : (
            `ticket ${test.data.number}`
          )}
        </span>
      )}
      {asking && (
        <Confirm title="Send a test ticket?" action="Send" busy={test.isPending} error={test.error} onConfirm={() => test.mutate()} onClose={() => setAsking(false)}>
          This opens a real ticket called “[Sentinel test]”, comments on it and closes it. You can delete it at Zoho.
          {routes.length > 0 && (
            <div className="mt-4">
              <Select label="Fill it in like" value={rule} onChange={(e) => setRule(e.target.value)} options={[{ value: '', label: 'Everything else' }, ...routes.map((r, i) => ({ value: String(i), label: `Rule ${i + 1}: ${[r.to.department.name, fieldsText(r.to.fields)].filter(Boolean).join(', ')}` }))]} />
            </div>
          )}
        </Confirm>
      )}
    </>
  )
}
