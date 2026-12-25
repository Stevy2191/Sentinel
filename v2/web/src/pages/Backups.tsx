import { useState, type ReactNode } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { BackupTable } from '../backups/BackupTable'
import { BACKUPS_KEY, keeps, took, useBackups, type Backup, type Backups as State } from '../backups/backups'
import { RestoreDialog } from '../backups/RestoreDialog'
import { CopiesDialog } from '../backups/CopiesDialog'
import { ScheduleDialog } from '../backups/ScheduleDialog'
import { UploadDialog } from '../backups/UploadDialog'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { useServerSettings, useSettingsForm, type ServerSetting } from '../settings/form'
import { bytes } from '../system/health'
import { Time } from '../time/Time'
import { Button, Card, Checkbox } from '../ui'
import { Chip } from '../ui/Chip'

/** Sentinel's backups of itself: how the last one went, when the next is,
 * and every one there is, to download or restore. */
export function Backups() {
  const client = useQueryClient()
  const state = useBackups()
  const settings = useServerSettings()
  const [open, setOpen] = useState<'schedule' | 'copies' | 'upload' | null>(null)
  const [restoring, setRestoring] = useState<Backup | null>(null)
  const refresh = () => client.invalidateQueries({ queryKey: BACKUPS_KEY })
  const start = useMutation({ mutationFn: () => api('POST', '/backups'), onSuccess: refresh })
  const s = state.data
  const job = s?.job
  const running = job?.running ?? false
  return (
    <div className="flex h-full min-h-0 flex-col gap-4">
      <PageHeader
        title="Backups"
        actions={
          <>
            <Button disabled={!s || running || s.no_place !== null} onClick={() => setOpen('upload')}>
              Upload backup to restore
            </Button>
            <Button variant="primary" disabled={!s || running || s.no_place !== null} busy={start.isPending || (running && job?.what === 'backup')} onClick={() => start.mutate()}>
              Back up now
            </Button>
          </>
        }
      />
      {running && job?.what === 'restore' ? (
        <Restoring />
      ) : (
        <>
          {state.isError && <ErrorState error={state.error} what="the backups" onRetry={() => void state.refetch()} />}
          <FormError error={start.error} />
          {job?.what === 'restore' && job.error && <Problem>The restore failed, and nothing was changed. {job.error}</Problem>}
          {s?.no_place && <Problem>{s.no_place}</Problem>}
          {s && !s.key_saved && !s.no_place && <SaveKey onSaved={refresh} />}
          <div className="grid gap-4 md:grid-cols-3">
            <Last s={s} />
            <Schedule settings={settings.data} onEdit={() => setOpen('schedule')} />
            <Copies s={s} settings={settings.data} onEdit={() => setOpen('copies')} />
          </div>
          {settings.data && <Holds settings={settings.data} />}
          <BackupTable backups={s?.backups ?? []} loading={state.isPending} busy={running} onRestore={setRestoring} />
        </>
      )}
      {open === 'schedule' && settings.data && <ScheduleDialog settings={settings.data} onClose={() => setOpen(null)} />}
      {open === 'copies' && settings.data && (
        <CopiesDialog
          settings={settings.data}
          onClose={() => {
            setOpen(null)
            void refresh()
          }}
        />
      )}
      {open === 'upload' && (
        <UploadDialog
          onClose={() => setOpen(null)}
          onRestore={(b) => {
            setOpen(null)
            setRestoring(b)
          }}
        />
      )}
      {restoring && <RestoreDialog backup={restoring} onClose={() => setRestoring(null)} />}
    </div>
  )
}

function Problem({ children }: { children: ReactNode }) {
  return (
    <p role="alert" className="rounded-md border border-crit/40 bg-crit/10 px-3 py-2 text-sm">
      {children}
    </p>
  )
}

/** The page asks on; when the server is back, it asks to sign in. */
function Restoring() {
  return (
    <div role="status" className="flex flex-1 flex-col items-center justify-center gap-4 text-center">
      <span className="h-8 w-8 animate-spin rounded-full border-4 border-brand border-r-transparent" aria-hidden />
      <p className="text-lg font-semibold">Restoring…</p>
      <p className="text-sm text-muted">Sentinel starts again by itself. Then sign in.</p>
    </div>
  )
}

function SaveKey({ onSaved }: { onSaved: () => Promise<unknown> }) {
  const saved = useMutation({ mutationFn: () => api('POST', '/backups/key-saved'), onSuccess: onSaved })
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-md border border-warn/40 bg-warn/10 px-4 py-3 text-sm">
      <div className="min-w-0 flex-1 space-y-1">
        <p>
          <strong>Save the backup key.</strong> Without it no backup opens. Print it on the server, and keep it somewhere else:
        </p>
        <code className="block select-all break-all font-mono text-xs">docker compose exec sentinel /usr/bin/sentinel-server backup-key</code>
        <FormError error={saved.error} />
      </div>
      <Button size="sm" busy={saved.isPending} onClick={() => saved.mutate()}>
        I saved it
      </Button>
    </div>
  )
}

function Big({ children }: { children: ReactNode }) {
  return <p className="text-xl font-semibold">{children}</p>
}

function Last({ s }: { s?: State }) {
  const last = s?.last
  return (
    <Card title="Last backup">
      <Big>{!s ? '…' : last ? <Time at={last.started_at} style="full" /> : 'None yet'}</Big>
      {last && (
        <p className="mt-1.5 text-sm">
          {last.error === null ? (
            <Chip kind="ok">
              ✓ OK · {bytes(last.bytes ?? 0)} · {took(last.finished_at - last.started_at)}
            </Chip>
          ) : (
            <>
              <Chip kind="crit">✕ Failed</Chip> <span className="[overflow-wrap:anywhere]">{last.error}</span>
            </>
          )}
        </p>
      )}
    </Card>
  )
}

function Schedule({ settings, onEdit }: { settings?: ServerSetting[]; onEdit: () => void }) {
  const value = (key: string) => settings?.find((x) => x.key === `backup.${key}`)?.value
  const n = (key: string) => Number(value(key) ?? 0)
  return (
    <Card
      title="Schedule"
      actions={
        <Button size="sm" disabled={!settings} aria-label="Change the schedule" onClick={onEdit}>
          Change
        </Button>
      }
    >
      <Big>{!settings ? '…' : value('nightly') === true ? `Nightly ${String(value('time'))}` : 'Off'}</Big>
      {settings && <p className="mt-1.5 text-sm text-muted">{keeps(n('keep_daily'), n('keep_weekly'), n('keep_monthly'))}</p>}
    </Card>
  )
}

function Copies({ s, settings, onEdit }: { s?: State; settings?: ServerSetting[]; onEdit: () => void }) {
  const on = settings?.some((x) => x.key === 'backup.copies' && x.value !== 'none')
  const c = on ? s?.copies : null
  return (
    <Card
      title="Copies elsewhere"
      actions={
        <Button size="sm" disabled={!settings} aria-label="Change where the copies go" onClick={onEdit}>
          Change
        </Button>
      }
    >
      <Big>{!s || !settings ? '…' : !on ? 'Off' : c?.ok_at ? <Time at={c.ok_at} style="full" /> : c ? 'None yet' : 'Copying…'}</Big>
      {c && (
        <p className="mt-1.5 text-sm">
          {c.error === null ? (
            <Chip kind="ok">
              ✓ OK · {c.files === 1 ? '1 backup' : `${c.files} backups`} · {bytes(c.bytes)}
            </Chip>
          ) : (
            <>
              <Chip kind="crit">✕ Failed</Chip> <span className="[overflow-wrap:anywhere]">{c.error}</span>
            </>
          )}
        </p>
      )}
      {c && c.error === null && <p className="mt-1.5 text-sm text-muted [overflow-wrap:anywhere]">{c.place}</p>}
    </Card>
  )
}

function Holds({ settings }: { settings: ServerSetting[] }) {
  const { form, dirty, save } = useSettingsForm(settings)
  return (
    <Card
      title="What a backup holds"
      actions={
        dirty && (
          <Button size="sm" variant="primary" busy={save.isPending} onClick={() => save.mutate()}>
            Save
          </Button>
        )
      }
    >
      <div className="flex flex-wrap gap-x-8 gap-y-2">
        <Checkbox label="Settings (hosts, rules, actions, people)" checked disabled readOnly />
        <Checkbox
          label="Problems and measurements"
          checked={form.value('backup.contents') === 'full'}
          disabled={!form.setting('backup.contents')?.editable}
          onChange={(e) => form.set('backup.contents', e.target.checked ? 'full' : 'settings')}
        />
      </div>
      <FormError error={save.error} />
    </Card>
  )
}
