import { useMemo, useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { Plus, Pencil, Trash2, ExternalLink, ArrowLeft, Globe, Search } from 'lucide-react'
import {
  useStatusPages,
  useStatusPage,
  useCreateStatusPage,
  useUpdateStatusPage,
  useDeleteStatusPage,
  useAddMonitorToPage,
  useRemoveMonitorFromPage,
  useUpdateMonitorPosition,
} from '@/hooks/useStatusPages'
import { useMonitors } from '@/hooks/useMonitors'
import { useToasts, Toaster } from '@/components/Toast'
import StatusPageForm, { statusPageToForm } from '@/components/StatusPageForm'
import MonitorList from '@/components/MonitorList'
import { formatDate } from '@/utils/formatters'
import type { StatusPageInput } from '@/types'
import ShimmerStatCard from '@/components/ShimmerStatCard'
import DashboardsHeader from '@/components/DashboardsHeader'
import { useCardShimmer } from '@/hooks/useCardShimmer'
import { useAuthContext } from '@/context/AuthContext'

type Mode = 'list' | 'create' | 'detail' | 'edit'

export default function StatusPages({ mode = 'list' }: { mode?: Mode }) {
  if (mode === 'create' || mode === 'edit') return <StatusPageEditor mode={mode} />
  if (mode === 'detail') return <StatusPageDetailView />
  return <StatusPageList />
}

// ---------------------------------------------------------------------------
// List
// ---------------------------------------------------------------------------
function StatusPageList() {
  const navigate = useNavigate()
  // Only admins may change status pages; everyone else can view them.
  const { currentUser } = useAuthContext()
  const isAdmin = !!currentUser?.is_admin
  const { pages, loading, error, refetch } = useStatusPages()
  const { delete: deletePage } = useDeleteStatusPage()
  const { toasts, push } = useToasts()
  const [confirmSlug, setConfirmSlug] = useState<string | null>(null)

  const doDelete = async () => {
    if (!confirmSlug) return
    try {
      await deletePage(confirmSlug)
      push('Status page deleted', 'success')
      await refetch()
    } catch {
      push('Delete failed', 'error')
    } finally {
      setConfirmSlug(null)
    }
  }

  const shimmer = useCardShimmer(['spTotal', 'spPublished', 'spDraft'])
  const publishedCount = pages.filter((p) => p.published).length

  return (
    <div className="space-y-6">
      <DashboardsHeader active="status" />

      {/* Overview. Counts come from the pages already loaded, so the figures
          always agree with the list below rather than a second query. */}
      <div className="grid gap-4 sm:grid-cols-3">
        <ShimmerStatCard
          title="Total Status Pages"
          value={pages.length}
          subtitle={pages.length === 1 ? 'page' : 'pages'}
          colorType="responseTime"
          onMouseMove={(e) => shimmer.handleCardMouseMove(e, 'spTotal')}
          onMouseEnter={() => shimmer.handleCardMouseEnter('spTotal')}
          onMouseLeave={() => shimmer.handleCardMouseLeave('spTotal')}
          showShimmer={shimmer.isShown('spTotal')}
          shimmerStyle={shimmer.getShimmerStyle('spTotal')}
        />
        <ShimmerStatCard
          title="Published"
          value={publishedCount}
          subtitle="publicly reachable"
          colorType="agents"
          onMouseMove={(e) => shimmer.handleCardMouseMove(e, 'spPublished')}
          onMouseEnter={() => shimmer.handleCardMouseEnter('spPublished')}
          onMouseLeave={() => shimmer.handleCardMouseLeave('spPublished')}
          showShimmer={shimmer.isShown('spPublished')}
          shimmerStyle={shimmer.getShimmerStyle('spPublished')}
        />
        <ShimmerStatCard
          title="Unpublished"
          value={pages.length - publishedCount}
          subtitle="draft only"
          colorType="incidents"
          onMouseMove={(e) => shimmer.handleCardMouseMove(e, 'spDraft')}
          onMouseEnter={() => shimmer.handleCardMouseEnter('spDraft')}
          onMouseLeave={() => shimmer.handleCardMouseLeave('spDraft')}
          showShimmer={shimmer.isShown('spDraft')}
          shimmerStyle={shimmer.getShimmerStyle('spDraft')}
        />
      </div>

      {error && (
        <div className="card flex items-center justify-between border-error-300 p-4">
          <span className="text-red-400">{error.message}</span>
          <button className="btn-secondary" onClick={() => void refetch()}>
            Retry
          </button>
        </div>
      )}

      {loading ? (
        <div className="text-slate-500">Loading…</div>
      ) : pages.length === 0 ? (
        <div className="card p-12 text-center text-slate-500">
          No status pages yet. Create your first one.
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {pages.map((p) => (
            <div key={p.id} className="card p-5 transition duration-150 hover:scale-[1.01] hover:shadow-card-hover">
              <div className="flex items-start justify-between">
                <div className="min-w-0">
                  <Link
                    to={`/public/status/${p.slug}`}
                    className="truncate text-lg font-bold text-primary-400 hover:underline"
                  >
                    /{p.slug}
                  </Link>
                  <div className="truncate font-medium">{p.name}</div>
                </div>
                <span
                  className={`shrink-0 rounded-md px-2 py-1 text-xs font-medium ${
                    p.published
                      ? 'bg-emerald-500/20 text-emerald-400'
                      : 'bg-white/5 text-slate-400'
                  }`}
                >
                  {p.published ? 'Published' : 'Draft'}
                </span>
              </div>

              {p.description && (
                <p className="mt-2 line-clamp-2 text-sm text-slate-400" title={p.description}>
                  {p.description}
                </p>
              )}

              <div className="mt-2 text-xs text-slate-400">
                {p.published ? 'Published' : 'Draft'} • {p.monitor_count ?? 0}{' '}
                {(p.monitor_count ?? 0) === 1 ? 'monitor' : 'monitors'}
              </div>
              <div className="mt-1 text-xs text-slate-400">Created {formatDate(p.created_at)}</div>

              <div className="mt-4 flex gap-2">
                <a
                  href={`/public/status/${p.slug}`}
                  target="_blank"
                  rel="noreferrer"
                  className="btn-secondary !py-1"
                >
                  <ExternalLink className="h-4 w-4" /> View
                </a>
                <button className="btn-secondary !py-1" onClick={() => navigate(`/status-pages/${p.slug}/detail`)}>
                  Manage
                </button>
                {isAdmin && (
                  <>
                    <button
                      className="btn-secondary !py-1"
                      onClick={() => navigate(`/status-pages/${p.slug}/edit`)}
                    >
                      <Pencil className="h-4 w-4" />
                    </button>
                    <button
                      className="btn-secondary !py-1 text-error-600"
                      onClick={() => setConfirmSlug(p.slug)}
                    >
                      <Trash2 className="h-4 w-4" />
                    </button>
                  </>
                )}
              </div>
            </div>
          ))}
        </div>
      )}

      {confirmSlug && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
          <div className="card w-full max-w-sm p-6">
            <h3 className="text-lg font-semibold">Delete status page?</h3>
            <p className="mt-2 text-sm text-slate-400">
              This deletes /{confirmSlug} and its monitor associations. This cannot be undone.
            </p>
            <div className="mt-6 flex justify-end gap-2">
              <button className="btn-secondary" onClick={() => setConfirmSlug(null)}>
                Cancel
              </button>
              <button className="btn bg-error-600 text-white hover:bg-error-700" onClick={() => void doDelete()}>
                Delete
              </button>
            </div>
          </div>
        </div>
      )}

      <Toaster toasts={toasts} />
    </div>
  )
}

// ---------------------------------------------------------------------------
// Create / Edit
// ---------------------------------------------------------------------------
function StatusPageEditor({ mode }: { mode: 'create' | 'edit' }) {
  const navigate = useNavigate()
  const { slug } = useParams<{ slug: string }>()
  const { toasts, push } = useToasts()

  const { pages } = useStatusPages()
  const { page, loading } = useStatusPage(mode === 'edit' ? slug : undefined)
  const { create, loading: creating, error: createErr } = useCreateStatusPage()
  const { update, loading: updating, error: updateErr } = useUpdateStatusPage(slug)

  const handleCreate = async (input: StatusPageInput) => {
    const created = await create(input)
    push(`Status page ${created.name} created`, 'success')
    navigate(`/status-pages/${created.slug}/detail`)
  }
  const handleUpdate = async (input: StatusPageInput) => {
    const updated = await update(input)
    push(`Status page ${updated.name} updated`, 'success')
    navigate(`/status-pages/${slug}/detail`)
  }

  if (mode === 'edit' && (loading || !page)) {
    return <div className="text-slate-500">Loading…</div>
  }

  return (
    <div className="max-w-2xl space-y-6">
      <button className="btn-secondary" onClick={() => navigate('/status-pages')}>
        <ArrowLeft className="h-4 w-4" /> Back
      </button>
      <h1 className="text-2xl font-bold">
        {mode === 'create' ? 'Create Status Page' : 'Edit Status Page'}
      </h1>
      {mode === 'create' ? (
        <StatusPageForm
          onSubmit={handleCreate}
          isLoading={creating}
          error={createErr}
          submitLabel="Create Page"
          existingSlugs={pages.map((p) => p.slug)}
          onCancel={() => navigate('/status-pages')}
        />
      ) : (
        <StatusPageForm
          initialValues={page ? statusPageToForm(page) : undefined}
          slugReadOnly
          onSubmit={handleUpdate}
          isLoading={updating}
          error={updateErr}
          submitLabel="Update Page"
          onCancel={() => navigate(`/status-pages/${slug}/detail`)}
        />
      )}
      <Toaster toasts={toasts} />
    </div>
  )
}

// ---------------------------------------------------------------------------
// Detail
// ---------------------------------------------------------------------------
function StatusPageDetailView() {
  const navigate = useNavigate()
  const { currentUser } = useAuthContext()
  const isAdmin = !!currentUser?.is_admin
  const { slug } = useParams<{ slug: string }>()
  const { toasts, push } = useToasts()

  const { page, monitors, loading, error, refetch } = useStatusPage(slug)
  const { monitors: allMonitors } = useMonitors({ limit: 500 })
  const { add } = useAddMonitorToPage()
  const { remove } = useRemoveMonitorFromPage()
  const { update: updatePosition } = useUpdateMonitorPosition(slug)

  const [showAdd, setShowAdd] = useState(false)
  const [selMonitors, setSelMonitors] = useState<Set<string>>(new Set())
  const [monitorFilter, setMonitorFilter] = useState('')
  const [groupName, setGroupName] = useState('')
  const [adding, setAdding] = useState(false)

  const pageMonitorIds = useMemo(() => new Set(monitors.map((m) => m.id)), [monitors])
  const available = useMemo(
    () => allMonitors.filter((m) => !pageMonitorIds.has(m.id)),
    [allMonitors, pageMonitorIds]
  )
  const filteredAvailable = useMemo(() => {
    const q = monitorFilter.trim().toLowerCase()
    if (!q) return available
    return available.filter((m) => m.name.toLowerCase().includes(q) || m.url.toLowerCase().includes(q))
  }, [available, monitorFilter])
  const allFilteredSelected =
    filteredAvailable.length > 0 && filteredAvailable.every((m) => selMonitors.has(m.id))

  const toggleMonitor = (id: string) => {
    setSelMonitors((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }
  const toggleSelectAllFiltered = () => {
    setSelMonitors((prev) => {
      const next = new Set(prev)
      if (allFilteredSelected) {
        filteredAvailable.forEach((m) => next.delete(m.id))
      } else {
        filteredAvailable.forEach((m) => next.add(m.id))
      }
      return next
    })
  }
  const closeAdd = () => {
    setShowAdd(false)
    setSelMonitors(new Set())
    setMonitorFilter('')
    setGroupName('')
  }

  // Added one request at a time (the API takes a single monitor per call), so
  // position increments correctly across the whole batch and a failure partway
  // through still leaves the earlier ones added rather than losing the batch.
  const handleAdd = async () => {
    if (!slug || selMonitors.size === 0) return
    setAdding(true)
    let nextPosition = monitors.length + 1
    let addedCount = 0
    try {
      for (const monitorId of selMonitors) {
        await add({ monitor_id: monitorId, group_name: groupName || undefined, position: nextPosition }, slug)
        nextPosition += 1
        addedCount += 1
      }
      push(addedCount === 1 ? 'Monitor added' : `${addedCount} monitors added`, 'success')
      closeAdd()
      await refetch()
    } catch (err) {
      push(
        `${(err as { message?: string }).message || 'Failed to add monitor'}${
          addedCount > 0 ? ` (${addedCount} added before the error)` : ''
        }`,
        'error'
      )
      await refetch()
    } finally {
      setAdding(false)
    }
  }

  const handleRemove = async (monitorId: string) => {
    if (!slug) return
    try {
      await remove(slug, monitorId)
      push('Monitor removed', 'success')
      await refetch()
    } catch {
      push('Failed to remove monitor', 'error')
    }
  }

  const handleUpdatePosition = async (monitorId: string, position: number) => {
    try {
      await updatePosition(monitorId, position)
      push('Position updated', 'success')
      await refetch()
    } catch (err) {
      push((err as { message?: string }).message || 'Failed to update position', 'error')
    }
  }

  if (loading && !page) return <div className="text-slate-500">Loading…</div>
  if (error || !page) {
    return (
      <div className="space-y-4">
        <div className="card p-6 text-slate-500">{error?.message ?? 'Status page not found.'}</div>
        <button className="btn-secondary" onClick={() => navigate('/status-pages')}>
          <ArrowLeft className="h-4 w-4" /> Back
        </button>
      </div>
    )
  }

  return (
    <div className="max-w-4xl space-y-6">
      <button className="btn-secondary" onClick={() => navigate('/status-pages')}>
        <ArrowLeft className="h-4 w-4" /> Back
      </button>

      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="flex items-center gap-3">
          {page.logo_url && (
            <img src={page.logo_url} alt="" className="h-10 w-10 rounded object-contain" />
          )}
          <div>
            <div className="flex items-center gap-2">
              <h1 className="text-2xl font-bold">{page.name}</h1>
              {page.theme_color && (
                <span
                  className="inline-block h-4 w-4 rounded-full border border-white/10"
                  style={{ backgroundColor: page.theme_color }}
                  title={page.theme_color}
                />
              )}
            </div>
            <div className="text-sm text-slate-500">/{page.slug}</div>
          </div>
          <span
            className={`rounded-md px-2 py-1 text-xs font-medium ${
              page.published
                ? 'bg-emerald-500/20 text-emerald-400'
                : 'bg-white/5 text-slate-400'
            }`}
          >
            {page.published ? 'Published' : 'Draft'}
          </span>
        </div>
        <div className="flex flex-wrap gap-2">
          {isAdmin && (
            <button className="btn-secondary" onClick={() => navigate(`/status-pages/${slug}/edit`)}>
              <Pencil className="h-4 w-4" /> Edit
            </button>
          )}
          <a
            href={`/public/status/${page.slug}`}
            target="_blank"
            rel="noreferrer"
            className="btn-secondary"
          >
            <Globe className="h-4 w-4" /> View Public Page
          </a>
        </div>
      </div>

      {page.description && (
        <p className="text-slate-400">{page.description}</p>
      )}

      <div className="card p-5">
        <div className="mb-3 flex items-center justify-between">
          <h2 className="font-semibold">Monitors on this page</h2>
          {isAdmin && (
            <button className="btn-primary !py-1.5" onClick={() => setShowAdd(true)}>
              <Plus className="h-4 w-4" /> Add Monitor
            </button>
          )}
        </div>
        <MonitorList
          monitors={monitors}
          onRemove={isAdmin ? (id) => void handleRemove(id) : undefined}
          onUpdatePosition={isAdmin ? handleUpdatePosition : undefined}
        />
      </div>

      {showAdd && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
          <div className="card flex max-h-[85vh] w-full max-w-md flex-col p-6">
            <h3 className="text-lg font-semibold">Add Monitors to Page</h3>
            <div className="mt-4 flex min-h-0 flex-1 flex-col space-y-4">
              <div>
                <div className="mb-1 flex items-center justify-between">
                  <span className="text-sm font-medium">Monitors</span>
                  {filteredAvailable.length > 0 && (
                    <button
                      type="button"
                      className="text-xs text-primary-400 hover:underline"
                      onClick={toggleSelectAllFiltered}
                    >
                      {allFilteredSelected ? 'Deselect all' : 'Select all'}
                    </button>
                  )}
                </div>
                <div className="relative">
                  <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400" />
                  <input
                    className="w-full rounded-md border border-white/10 bg-slate-900/60 py-2 pl-9 pr-3 text-sm text-white placeholder-slate-500"
                    placeholder="Search by name or URL"
                    value={monitorFilter}
                    onChange={(e) => setMonitorFilter(e.target.value)}
                  />
                </div>
                {available.length === 0 ? (
                  <p className="mt-2 text-xs text-slate-500">All monitors are already on this page.</p>
                ) : (
                  <div className="mt-2 max-h-64 space-y-1 overflow-y-auto rounded-md border border-white/10 p-2">
                    {filteredAvailable.length === 0 ? (
                      <p className="p-2 text-xs text-slate-500">No monitors match "{monitorFilter}".</p>
                    ) : (
                      filteredAvailable.map((m) => (
                        <label
                          key={m.id}
                          className="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-sm hover:bg-white/5"
                        >
                          <input
                            type="checkbox"
                            checked={selMonitors.has(m.id)}
                            onChange={() => toggleMonitor(m.id)}
                            className="h-4 w-4 shrink-0 rounded border-white/20 bg-slate-900/60"
                          />
                          <span className="min-w-0 flex-1 truncate">{m.name}</span>
                          <span className="shrink-0 truncate text-xs text-slate-500">{m.url}</span>
                        </label>
                      ))
                    )}
                  </div>
                )}
                {selMonitors.size > 0 && (
                  <p className="mt-1 text-xs text-slate-400">
                    {selMonitors.size} monitor{selMonitors.size === 1 ? '' : 's'} selected
                  </p>
                )}
              </div>
              <label className="block">
                <span className="mb-1 block text-sm font-medium">Group (optional)</span>
                <input
                  className="w-full rounded-md border border-white/10 bg-slate-900/60 px-3 py-2 text-sm text-white placeholder-slate-500"
                  value={groupName}
                  onChange={(e) => setGroupName(e.target.value)}
                  placeholder="APIs"
                />
                <span className="mt-1 block text-xs text-slate-500">Applied to every monitor added now.</span>
              </label>
            </div>
            <div className="mt-6 flex justify-end gap-2">
              <button className="btn-secondary" onClick={closeAdd}>
                Cancel
              </button>
              <button
                className="btn-primary"
                disabled={selMonitors.size === 0 || adding}
                onClick={() => void handleAdd()}
              >
                {adding
                  ? 'Adding…'
                  : selMonitors.size > 1
                    ? `Add ${selMonitors.size} Monitors`
                    : 'Add Monitor'}
              </button>
            </div>
          </div>
        </div>
      )}

      <Toaster toasts={toasts} />
    </div>
  )
}
