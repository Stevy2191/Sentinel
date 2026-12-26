import { useState } from 'react'
import { Link, useParams } from 'react-router'
import { useCrumb } from '../app/crumb'
import { usePageTitle } from '../app/page-title'
import { can, canEverywhere, useMe } from '../auth/session'
import { DowntimeForm } from '../downtime/DowntimeForm'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { FolderDialog } from '../folders/FolderDialogs'
import { useFolders, type Folder } from '../inventory/queries'
import { useMapChoices } from '../map/map'
import { SiteMap } from '../map/SiteMap'
import { ActiveProblems } from '../overview/ActiveProblems'
import { CircuitsCard } from '../sites/CircuitsCard'
import { RedundancyCard } from '../sites/RedundancyCard'
import { TONES } from '../status/states'
import { CellChip } from '../surveillance/CellChip'
import { look, useSurveillance, worst } from '../surveillance/surveillance'
import { Button, Card, buttonClass, cx } from '../ui'

export function SiteDetail() {
  const { id = '' } = useParams()
  const folders = useFolders()
  const site = folders.data?.find((f) => String(f.id) === id && f.site)
  useCrumb(site?.name)
  usePageTitle(site?.name ?? 'Site')
  if (site && folders.data) return <Detail key={site.id} site={site} folders={folders.data} />
  if (folders.isError) return <ErrorState error={folders.error} what="the site" onRetry={() => void folders.refetch()} full />
  if (folders.isPending) return <div className="h-60 animate-pulse rounded-xl bg-raised" />
  return (
    <EmptyState title="There is no such site">
      <Link to="/sites" className={buttonClass()}>
        All sites
      </Link>
    </EmptyState>
  )
}

/** One place: its lines to the outside, its hosts and what is wrong there. */
function Detail({ site, folders }: { site: Folder; folders: Folder[] }) {
  const me = useMe()
  const board = useSurveillance()
  const [open, setOpen] = useState<'downtime' | 'edit'>()
  const cells = board.data?.sites.find((s) => s.id === site.id)?.cells ?? []
  const state = cells.length > 0 && look(worst(cells))
  const networks = site.site?.networks ?? []
  const mapped = useMapChoices().data?.some((m) => m.id === site.id)
  const roles = cells.length > 0 && (
    <Card title="Hosts by role">
      <div className="flex flex-wrap gap-2">
        {cells.map((c) => (
          <CellChip key={c.tag ?? 0} cell={c} site={site.id} />
        ))}
      </div>
    </Card>
  )
  const nets = networks.length > 0 && (
    <Card title="Networks">
      <ul className="md:max-h-60 space-y-1.5 overflow-y-auto font-mono text-sm">
        {networks.map((n) => (
          <li key={n}>{n}</li>
        ))}
      </ul>
    </Card>
  )
  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        {state && (
          <span title={state.name} className={cx('whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold', TONES[state.tone])}>
            <span aria-hidden>{state.icon}</span> {state.word}
          </span>
        )}
        <h1 className="break-words text-2xl font-semibold">{site.name}</h1>
        <p className="text-sm text-muted">
          <Link to={`/hosts?folder_id=${site.id}`} className="hover:text-fg hover:underline">
            {site.hosts === 1 ? '1 host' : `${site.hosts} hosts`}
          </Link>
          {site.site?.address && ` · ${site.site.address}`}
        </p>
        <div className="ml-auto flex gap-2">
          {can(me, 'problems.act') && <Button onClick={() => setOpen('downtime')}>Plan downtime</Button>}
          {canEverywhere(me, 'inventory.edit') && <Button onClick={() => setOpen('edit')}>Edit</Button>}
        </div>
      </div>
      <CircuitsCard site={site} />
      <div className="grid gap-4 xl:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <div className="flex min-w-0 flex-col gap-4">
          {/* The map fills the other column, so both end at the same height. */}
          {mapped && roles}
          <RedundancyCard site={site} sites={folders.filter((f) => f.site)} />
          <ActiveProblems site={String(site.id)} />
          {mapped && nets}
        </div>
        <div className="grid min-w-0 content-start items-start gap-4 md:grid-cols-2 xl:flex xl:flex-col xl:items-stretch">
          {mapped && <SiteMap site={site.id} />}
          {!mapped && roles}
          {!mapped && nets}
          {site.notes_html && (
            <Card title="Notes">
              <div className="help-text text-sm" dangerouslySetInnerHTML={{ __html: site.notes_html }} />
            </Card>
          )}
        </div>
      </div>
      {open === 'downtime' && <DowntimeForm targets={[{ name: site.name, input: { kind: 'folder', folder_id: site.id } }]} onClose={() => setOpen(undefined)} />}
      {open === 'edit' && <FolderDialog folders={folders} folder={site} site onClose={() => setOpen(undefined)} />}
    </div>
  )
}
