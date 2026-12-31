import { useState } from 'react'
import { useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { can, useMe } from '../auth/session'
import { ErrorState } from '../feedback/ErrorState'
import type { CustomField } from '../fields/custom-fields'
import { FieldDialog } from '../fields/FieldDialog'
import { FieldsTab } from '../fields/FieldsTab'
import { useEveryTagGroup, type TagGroup } from '../inventory/queries'
import { SiftedTable } from '../list/SiftedTable'
import type { Facet } from '../list/sift'
import { groupMatches } from '../tags/choices'
import { DeleteGroupDialog, GroupDialog, ResetDialog } from '../tags/GroupDialogs'
import { LabelsCard } from '../tags/LabelsCard'
import { NeedsALook } from '../tags/NeedsALook'
import { Button, Tabs, type Column } from '../ui'

const TABS = ['tags', 'fields'] as const

type Dialog = { kind: 'new' | 'reset' | 'new-field' } | { kind: 'edit-field'; field: CustomField } | { kind: 'edit' | 'delete'; group: TagGroup }

const STEPS = [
  ['Ready on day one', 'Seven groups come with sensible choices. Rename, add or hide them any time. They cannot be deleted, because rules use them.'],
  ['Filled in for you', 'When a host is added, Sentinel sets what it can tell. What it is unsure about goes to “Needs a look” below.'],
  ['Used everywhere', 'Rules, filters and lists pick hosts by their tags. Each row says what the group is for.'],
]

/** The tag groups, the guesses to look at, the labels in use, and the custom
 * fields. */
export function Tags() {
  const [params, setParams] = useSearchParams()
  const tab = TABS.find((t) => t === params.get('tab')) ?? 'tags'
  const mayManage = can(useMe(), 'settings.manage')
  const [dialog, setDialog] = useState<Dialog | null>(null)
  const close = () => setDialog(null)
  return (
    <div className={tab === 'fields' ? 'flex flex-col gap-4 md:h-full' : 'flex flex-col gap-4'}>
      <PageHeader
        title="Tags and labels"
        detail={tab === 'tags' && 'Sentinel ships with a starter set and fills most of it in for you.'}
        actions={
          mayManage &&
          (tab === 'fields' ? (
            <Button variant="primary" onClick={() => setDialog({ kind: 'new-field' })}>
              + Field
            </Button>
          ) : (
            <>
              <Button onClick={() => setDialog({ kind: 'reset' })}>Reset built-ins to defaults</Button>
              <Button variant="primary" onClick={() => setDialog({ kind: 'new' })}>
                + Your own group
              </Button>
            </>
          ))
        }
      />
      <Tabs
        label="Tags and labels"
        fill={tab === 'fields'}
        value={tab}
        onChange={(key) => setParams(key === 'tags' ? {} : { tab: key }, { replace: true, flushSync: true })}
        items={[
          { key: 'tags', label: 'Tags and labels' },
          { key: 'fields', label: 'Custom fields' },
        ]}
      >
        {tab === 'fields' ? <FieldsTab onEdit={mayManage ? (field) => setDialog({ kind: 'edit-field', field }) : undefined} /> : <TagsTab onEdit={mayManage ? (group) => setDialog({ kind: 'edit', group }) : undefined} />}
      </Tabs>
      {dialog?.kind === 'new-field' && <FieldDialog onClose={close} />}
      {dialog?.kind === 'edit-field' && <FieldDialog key={dialog.field.id} field={dialog.field} onClose={close} />}
      {dialog?.kind === 'new' && <GroupDialog onClose={close} onDelete={close} />}
      {dialog?.kind === 'reset' && <ResetDialog onClose={close} />}
      {dialog?.kind === 'edit' && <GroupDialog key={dialog.group.id} group={dialog.group} onClose={close} onDelete={() => setDialog({ kind: 'delete', group: dialog.group })} />}
      {dialog?.kind === 'delete' && <DeleteGroupDialog group={dialog.group} onClose={close} />}
    </div>
  )
}

function TagsTab({ onEdit }: { onEdit?: (group: TagGroup) => void }) {
  const groups = useEveryTagGroup()
  return (
    <div className="flex flex-col gap-4">
      <ol className="grid gap-4 md:grid-cols-3">
        {STEPS.map(([title, text], i) => (
          <li key={title} className="rounded-lg light-edge bg-surface p-4 text-sm">
            <p className="flex items-center gap-2 font-semibold">
              <span className="grid h-6 w-6 place-items-center rounded-full bg-brand/15 text-xs text-brand">{i + 1}</span>
              {title}
            </p>
            <p className="mt-1.5 text-muted">{text}</p>
          </li>
        ))}
      </ol>
      {groups.isError ? (
        <ErrorState error={groups.error} what="the tag groups" onRetry={() => void groups.refetch()} />
      ) : groups.isPending ? (
        <div className="h-96 animate-pulse rounded-xl bg-surface" />
      ) : (
        <Groups groups={groups.data} onEdit={onEdit} />
      )}
      <div className="grid gap-4 xl:grid-cols-2">
        <NeedsALook />
        <LabelsCard />
      </div>
    </div>
  )
}

const FACETS: Facet<TagGroup>[] = [
  { key: 'made', label: 'Made by', of: (g) => (g.built_in ? { key: 'sentinel', name: 'Built-in' } : { key: 'you', name: 'Yours' }) },
  { key: 'state', label: 'State', of: (g) => (g.hidden ? { key: 'hidden', name: 'Hidden' } : g.to_check > 0 ? { key: 'check', name: 'To check' } : g.unset > 0 ? { key: 'unset', name: 'Some hosts unset' } : { key: 'done', name: 'Filled in' }) },
]

function Groups({ groups, onEdit }: { groups: TagGroup[]; onEdit?: (group: TagGroup) => void }) {
  const own = groups.filter((g) => !g.built_in).length
  const columns: Column<TagGroup>[] = [
    {
      key: 'name',
      header: 'Group',
      sortValue: (g) => g.name,
      render: (g) => (
        <span className="whitespace-nowrap">
          <span className="font-semibold">{g.name}</span>
          <br />
          <Chip kind={g.built_in ? 'plain' : 'own'}>{g.built_in ? 'Built-in' : 'Yours'}</Chip> {g.hidden && <Chip kind="plain">Hidden</Chip>}
        </span>
      ),
    },
    { key: 'choices', header: 'Choices', sortValue: (g) => g.choices.length, render: (g) => <div className="md:min-w-48">{g.choices.map((c) => c.name).join(' · ') || <span className="text-muted">None yet</span>}</div> },
    { key: 'filled', header: 'Filled in by', sortValue: (g) => g.filled_by || 'You pick', render: (g) => <div className="md:min-w-40">{g.filled_by || 'You pick'}</div> },
    { key: 'about', header: 'What it is for', sortValue: (g) => g.description || null, render: (g) => <div className="md:min-w-40">{g.description || <span className="text-muted">—</span>}</div> },
    {
      key: 'hosts',
      header: 'Hosts',
      sortValue: (g) => g.hosts,
      render: (g) => (
        <span className="whitespace-nowrap tabular-nums">
          {g.hosts.toLocaleString('en-US')} {g.to_check > 0 ? <Chip kind="warn">{g.to_check} to check</Chip> : g.unset > 0 && <Chip kind="plain">{g.unset} unset</Chip>}
        </span>
      ),
    },
    ...(onEdit
      ? [
          {
            key: 'edit',
            header: '',
            align: 'right' as const,
            render: (g: TagGroup) => (
              <Button size="sm" aria-label={`Edit ${g.name}`} onClick={() => onEdit(g)}>
                Edit
              </Button>
            ),
          },
        ]
      : []),
  ]
  return (
    <section aria-labelledby="tag-groups" className="min-w-0 space-y-3">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <h2 id="tag-groups" className="font-semibold">
          Tag groups
        </h2>
        <p className="text-sm text-muted">
          {groups.length - own} built-in{own > 0 && ` · ${own} yours`}
        </p>
      </div>
      <SiftedTable label="Tag groups" columns={columns} rows={groups} rowKey={(g) => String(g.id)} facets={FACETS} fits={groupMatches} placeholder="Search groups or choices" />
    </section>
  )
}

const CHIP = { plain: 'bg-raised', own: 'bg-ok/15 text-ok', warn: 'bg-warn/15 text-warn' }

function Chip({ kind, children }: { kind: keyof typeof CHIP; children: React.ReactNode }) {
  return <span className={`inline-block rounded px-2 py-0.5 text-[13px] font-medium ${CHIP[kind]}`}>{children}</span>
}
