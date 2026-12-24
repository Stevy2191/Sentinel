import { useRef, useState } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { folderPath, useFolders, type Folder } from '../inventory/queries'
import { HostsTab } from '../nagios/HostsTab'
import { count, MAX_BYTES, noChoices, nothingToDo, type Choices, type ImportFile, type Plan } from '../nagios/plan'
import { CommandsTab, GroupsTab, PeopleTab, PeriodsTab, UnreadTab } from '../nagios/tabs'
import { usePeople } from '../users/access'
import { Button, Card, Checkbox, Modal, Select, Tabs, buttonClass, cx } from '../ui'

interface Files {
  /** Tells one choice of files from the next. */
  id: number
  list: ImportFile[]
}

/** Bringing over a Nagios setup: choose its files, look, import. */
export function NagiosImport() {
  const folders = useFolders()
  if (folders.isError && !folders.data) return <ErrorState error={folders.error} what="the folders" onRetry={() => void folders.refetch()} />
  if (!folders.data?.[0]) return <Loading />
  return <Import folders={folders.data} top={folders.data[0].id} />
}

function Import({ folders, top }: { folders: Folder[]; top: number }) {
  const client = useQueryClient()
  const [files, setFiles] = useState<Files | null>(null)
  const [choices, setChoices] = useState<Choices>(() => noChoices(top))
  const [asking, setAsking] = useState(false)
  const plan = useQuery({
    queryKey: ['nagios', files?.id, choices],
    queryFn: ({ signal }) => api<Plan>('POST', '/nagios/preview', { files: files?.list, choices }, signal),
    enabled: files !== null,
    placeholderData: keepPreviousData,
    // Files and passwords in them stay no longer than the page.
    gcTime: 0,
    staleTime: Infinity,
    refetchOnWindowFocus: false,
    retry: false,
  })
  const run = useMutation({
    mutationFn: () => api<Plan>('POST', '/nagios/import', { files: files?.list, choices, preview_id: plan.data?.preview_id }),
    onSuccess: () => {
      setAsking(false)
      void client.invalidateQueries({ predicate: (q) => q.queryKey[0] !== 'nagios' })
    },
    // Someone changed something: show how it is now.
    onError: () => void plan.refetch(),
  })
  const change = (part: Partial<Choices>) => setChoices((c) => ({ ...c, ...part }))
  const p = files ? plan.data : undefined
  if (run.data) return <Done plan={run.data} />
  return (
    <div className="space-y-4">
      <PageHeader
        title="Nagios import"
        actions={
          p && (
            <Button variant="primary" disabled={plan.isFetching || plan.isError || nothingToDo(p)} title={nothingToDo(p) ? 'There is nothing new in these files' : undefined} onClick={() => setAsking(true)}>
              Import…
            </Button>
          )
        }
      />
      <Chooser
        files={files?.list}
        onFiles={(list) => {
          setFiles({ id: (files?.id ?? 0) + 1, list })
          setChoices((c) => ({ ...noChoices(c.folder_id), intervals: c.intervals }))
        }}
      />
      {files && plan.isPending && <Loading />}
      {files && <FormError error={plan.error} />}
      {p && (
        <div className={cx('space-y-4', plan.isPlaceholderData && 'opacity-70')} aria-busy={plan.isFetching}>
          <Totals plan={p} />
          <Card title="How">
            <div className="grid gap-x-8 gap-y-4 lg:grid-cols-[minmax(0,20rem)_1fr]">
              <Select label="Put new hosts in" value={String(choices.folder_id)} onChange={(e) => change({ folder_id: Number(e.target.value) })} options={folders.map((f) => ({ value: String(f.id), label: folderPath(f) }))} />
              <div className="grid content-start gap-3 sm:grid-cols-2">
                <Checkbox label="Make its host groups" checked={choices.host_groups} onChange={(e) => change({ host_groups: e.target.checked })} />
                <Checkbox label="Make user groups of its contact groups" checked={choices.user_groups} onChange={(e) => change({ user_groups: e.target.checked })} />
                <Checkbox label="Make its time periods" checked={choices.time_periods} onChange={(e) => change({ time_periods: e.target.checked })} />
                <Checkbox label="Keep how often Nagios checked each host" checked={choices.intervals} onChange={(e) => change({ intervals: e.target.checked })} />
                {p.counts.hosts_existing > 0 && <Checkbox label="Leave hosts that are already here as they are" checked={choices.leave_existing} onChange={(e) => change({ leave_existing: e.target.checked })} />}
              </div>
            </div>
          </Card>
          <Details plan={p} folders={folders} choices={choices} onChange={change} />
        </div>
      )}
      {asking && p && (
        <Modal
          open
          onClose={() => setAsking(false)}
          title="Import this?"
          size="sm"
          footer={
            <>
              <Button onClick={() => setAsking(false)}>Cancel</Button>
              <Button variant="primary" busy={run.isPending} disabled={plan.isFetching} onClick={() => run.mutate()}>
                Import
              </Button>
            </>
          }
        >
          <div className="space-y-3 text-sm">
            <p>
              {count(p.counts.hosts_new, 'new host')} and {count(p.counts.services_new, 'new check')}. Sentinel starts checking them right away, and sends alerts about them as your actions say.
            </p>
            <FormError error={run.error} />
          </div>
        </Modal>
      )}
    </div>
  )
}

function Chooser({ files, onFiles }: { files?: ImportFile[]; onFiles: (files: ImportFile[]) => void }) {
  const input = useRef<HTMLInputElement>(null)
  const [error, setError] = useState<string | null>(null)
  const choose = async (list: FileList | null) => {
    if (!list || list.length === 0) return
    const chosen = Array.from(list)
    if (chosen.reduce((n, f) => n + f.size, 0) > MAX_BYTES) {
      setError('These files are over 30 MB together. objects.cache alone is enough.')
      return
    }
    try {
      const read = await Promise.all(chosen.map(async (f) => ({ name: f.name, text: await f.text() })))
      setError(null)
      onFiles(read)
    } catch {
      setError('A file could not be read. Choose the files again.')
    }
  }
  return (
    <Card title="Nagios files">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm">
        <Button variant={files ? 'secondary' : 'primary'} onClick={() => input.current?.click()}>
          {files ? 'Choose other files' : 'Choose files'}
        </Button>
        <input
          ref={input}
          type="file"
          multiple
          hidden
          aria-label="Nagios files"
          onChange={(e) => {
            void choose(e.target.files)
            // The same file can be chosen again after a change.
            e.target.value = ''
          }}
        />
        <p className="min-w-0 break-words text-muted">
          {files ? (
            files.length > 4 ? (
              count(files.length, 'file')
            ) : (
              files.map((f) => f.name).join(', ')
            )
          ) : (
            <>
              <code>objects.cache</code> from the Nagios server is enough.{' '}
              <Link to="/help/moving-from-nagios" className="text-brand hover:underline">
                Where to find it
              </Link>
            </>
          )}
        </p>
      </div>
      {error && (
        <p role="alert" className="mt-3 text-sm text-crit">
          {error}
        </p>
      )}
    </Card>
  )
}

function Totals({ plan }: { plan: Plan }) {
  const c = plan.counts
  const rows = [
    ['Hosts', [[c.hosts_new, 'new'], [c.hosts_existing, 'already here'], [c.hosts_out, 'left out']]],
    ['Checks', [[c.services_new, 'new'], [c.services_existing, 'already here'], [c.services_waiting, 'later'], [c.services_out, 'left out']]],
  ] as const
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      {rows.map(([title, parts]) => (
        <Card key={title} title={title}>
          <dl className="flex flex-wrap gap-x-8 gap-y-2">
            {parts.map(([n, what]) => (
              <div key={what} className="flex flex-col-reverse">
                <dt className="text-xs text-muted">{what}</dt>
                <dd className="text-2xl font-semibold tabular-nums">{n.toLocaleString('en-US')}</dd>
              </div>
            ))}
          </dl>
        </Card>
      ))}
    </div>
  )
}

function Details({ plan, folders, choices, onChange }: { plan: Plan; folders: Folder[]; choices: Choices; onChange: (part: Partial<Choices>) => void }) {
  const people = usePeople()
  const [tab, setTab] = useState<'hosts' | 'commands' | 'groups' | 'people' | 'periods' | 'unread'>('hosts')
  return (
    <section aria-label="What comes over" className="rounded-xl border border-line bg-surface p-5">
      <Tabs
        label="What comes over"
        value={tab}
        onChange={setTab}
        items={[
          { key: 'hosts', label: 'Hosts', count: plan.hosts.length },
          { key: 'commands', label: 'Commands', count: plan.commands.length },
          { key: 'groups', label: 'Host groups', count: plan.host_groups.length },
          { key: 'people', label: 'People', count: plan.contacts.length },
          { key: 'periods', label: 'Time periods', count: plan.time_periods.length },
          ...(plan.warnings.length > 0 ? [{ key: 'unread' as const, label: 'Not read', count: plan.warnings.length }] : []),
        ]}
      >
        {tab === 'hosts' && <HostsTab hosts={plan.hosts} folders={folders} without={choices.without} onWithout={(without) => onChange({ without })} />}
        {tab === 'commands' && <CommandsTab plan={plan} onChoice={(command, choice) => onChange({ commands: { ...choices.commands, [command]: choice } })} />}
        {tab === 'groups' && (
          <GroupsTab
            plan={plan}
            folders={folders}
            onFolder={(group, folder) => {
              const others = Object.entries(choices.folders).filter(([g]) => g !== group)
              onChange({ folders: Object.fromEntries(folder === null ? others : [...others, [group, folder]]) })
            }}
          />
        )}
        {tab === 'people' && <PeopleTab plan={plan} people={people.data ?? []} onPerson={(contact, user) => onChange({ people: { ...choices.people, [contact]: user } })} />}
        {tab === 'periods' && <PeriodsTab plan={plan} />}
        {tab === 'unread' && <UnreadTab plan={plan} />}
      </Tabs>
    </section>
  )
}

function Done({ plan }: { plan: Plan }) {
  const push = plan.hosts.flatMap((h) => h.services.filter((s) => s.kind === 'push' && s.outcome === 'new').map((s) => `${s.name} on ${h.name}`))
  return (
    <div className="space-y-4">
      <PageHeader title="Nagios import" />
      <Card title="Imported">
        <div className="space-y-4 text-sm">
          <p>
            {count(plan.counts.hosts_new, 'new host')} and {count(plan.counts.services_new, 'new check')}. The first results show in about a minute.
          </p>
          {push.length > 0 && (
            <div>
              <p>These wait for reports. Make an address for each on its page and send the reports there:</p>
              <ul className="mt-1 max-h-60 list-disc overflow-auto pl-5">
                {push.map((name) => (
                  <li key={name}>{name}</li>
                ))}
              </ul>
            </div>
          )}
          <Link to="/hosts" className={buttonClass('primary')}>
            Open Hosts
          </Link>
        </div>
      </Card>
    </div>
  )
}
