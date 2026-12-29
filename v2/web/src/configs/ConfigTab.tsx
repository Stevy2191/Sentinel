import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useSearchParams } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { useStepUp } from '../auth/step-up'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { save as saveFile } from '../graphs/export'
import type { Host } from '../host/host'
import { useHostRules } from '../host/settings-source'
import { SettingDialog } from '../inventory/SettingDialog'
import { SETTINGS } from '../inventory/settings'
import { SHARED, signInFor, signInOptions, useOwnCredentials } from '../own-credentials/own'
import { formatTime } from '../time/format'
import { Time } from '../time/Time'
import { useTimeZone } from '../time/useTimeZone'
import { Button, Select, cx, useNarrow } from '../ui'
import { CopyBadge } from './CopyBadge'
import { deltaText, useCopyNow, useDiff, useHostConfig, useText, type HostConfig, type RuleResult, type Version } from './configs'
import { systemName } from './systems'
import { DiffView, WholeText } from './DiffView'

/** The copies of a device's configuration. */
export function ConfigTab({ host }: { host: Host }) {
  const config = useHostConfig(host.id)
  if (config.data) return <Copies host={host} config={config.data} />
  if (config.isError) return <ErrorState error={config.error} what="the configuration" onRetry={() => void config.refetch()} />
  return <Loading />
}

function Copies({ host, config }: { host: Host; config: HostConfig }) {
  const me = useMe()
  const now = useCopyNow(host.id)
  const [choosing, setChoosing] = useState(false)
  const [signIn, setSignIn] = useState('')
  const own = useOwnCredentials().data ?? []
  const shared = config.state !== 'no_sign_in'
  const ownId = signInFor(signIn, own, shared)
  const [params] = useSearchParams()
  const [picked, setPicked] = useState(Number(params.get('version')) || undefined)
  const versions = config.latest
  const at = versions.find((v) => v.id === picked) ?? versions[0]
  const def = SETTINGS.find((s) => s.key === 'ssh.credentials')
  const chosen = useHostRules(host.id, choosing).data?.flatMap((s) => s.settings).find((s) => s.key === def?.key)
  const mayEdit = can(me, 'inventory.edit')
  const broken = config.results.filter((r) => !r.ok)
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-xl border border-line bg-surface px-5 py-3 text-sm">
        <CopyBadge state={config.state} />
        {config.copied_at && (
          <span>
            Last copy <Time at={config.copied_at} style="relative" />
          </span>
        )}
        <span className="text-muted">{systemName(config.system)}</span>
        {(config.state === 'failing' || !shared) && config.error && <span className="min-w-0 basis-full break-words text-warn sm:basis-auto">{config.error}</span>}
        {config.state === 'first_by_hand' && <span className="min-w-0 basis-full sm:basis-auto">A rule added this host. Check that it is yours, then make the first copy: that sends it the password.</span>}
        <span className="ml-auto flex flex-wrap items-center gap-2">
          {mayEdit && def && (
            <Button size="sm" onClick={() => setChoosing(true)}>
              Sign-in
            </Button>
          )}
          {can(me, 'problems.act') && own.length > 0 && (
            <label className="flex items-center gap-2">
              <span className="text-muted">Sign in as</span>
              <select value={ownId ? String(ownId) : SHARED} onChange={(e) => setSignIn(e.target.value)} className="h-9 max-w-56 rounded-md border border-line bg-bg px-2 text-sm">
                {signInOptions(own, shared).map((o) => (
                  <option key={o.value} value={o.value}>
                    {o.label}
                  </option>
                ))}
              </select>
            </label>
          )}
          {can(me, 'problems.act') && (shared || ownId) && (
            <Button size="sm" variant="primary" busy={now.isPending || config.state === 'running'} onClick={() => now.mutate(ownId)}>
              Back up now
            </Button>
          )}
        </span>
      </div>
      <FormError error={now.error} />
      {config.new_key && <NewKey host={host.id} config={config} />}
      {broken.length > 0 && <Broken results={broken} of={config.results.length} />}
      {at && (
        <div className="grid gap-4 lg:h-[max(30rem,calc(100dvh-20rem))] lg:grid-cols-[17rem_minmax(0,1fr)]">
          <Versions versions={versions} picked={at.id} onPick={setPicked} />
          <Viewer key={at.id} host={host} versions={versions} version={at} newest={at.id === versions[0]?.id} broken={broken} mayRead={can(me, 'configs.view')} />
        </div>
      )}
      {choosing && def && chosen && <SettingDialog of={{ host: host.id }} description={`For ${host.name} only.`} def={def} value={chosen.value} here={chosen.source.kind === 'host'} onClose={() => setChoosing(false)} />}
    </div>
  )
}

function Versions({ versions, picked, onPick }: { versions: Version[]; picked: number; onPick: (id: number) => void }) {
  const name = (v: Version) => (v.first ? 'First copy' : deltaText(v))
  const zone = useTimeZone()
  if (useNarrow()) return <Select label="Version" value={String(picked)} onChange={(e) => onPick(Number(e.target.value))} options={versions.map((v) => ({ value: String(v.id), label: `${formatTime(new Date(v.at), zone)} · ${name(v)}` }))} />
  return (
    <nav aria-label="Versions" className="max-h-72 overflow-y-auto rounded-xl border border-line bg-surface p-2 lg:max-h-none">
      <ol>
        {versions.map((v, i) => (
          <li key={v.id}>
            <button type="button" aria-current={v.id === picked || undefined} onClick={() => onPick(v.id)} className={cx('flex w-full flex-wrap items-baseline justify-between gap-x-3 rounded-md px-3 py-2 text-left text-sm', v.id === picked ? 'bg-nav-active' : 'hover:bg-raised')}>
              <span className="font-medium">
                <Time at={v.at} />
              </span>
              <span className="tabular-nums text-muted">{name(v)}</span>
              {i === 0 && <span className="basis-full text-xs text-muted">Now on the device</span>}
            </button>
          </li>
        ))}
      </ol>
    </nav>
  )
}

function Viewer({ host, versions, version, newest, broken, mayRead }: { host: Host; versions: Version[]; version: Version; newest: boolean; broken: RuleResult[]; mayRead: boolean }) {
  const [whole, setWhole] = useState(version.first)
  const [from, setFrom] = useState<number>()
  const guard = useStepUp()
  const zone = useTimeZone()
  const diff = useDiff(host.id, whole ? undefined : version.id, from)
  const text = useText(host.id, whole ? version.id : undefined)
  const original = useMutation({ mutationFn: () => guard(() => api<{ text: string }>('POST', `/hosts/${host.id}/config/${version.id}/original`)) })
  const shown = original.data?.text ?? text.data?.text
  const before = versions.filter((v) => v.id < version.id)
  const mode = (to: boolean, name: string) => (
    <button type="button" aria-pressed={whole === to} onClick={() => setWhole(to)} className={cx('h-9 px-4 text-sm', whole === to ? 'bg-nav-active' : 'text-muted hover:text-fg')}>
      {name}
    </button>
  )
  const active = whole ? text : diff
  return (
    <section aria-label="Configuration" className="flex min-w-0 flex-col overflow-hidden rounded-xl border border-line bg-surface">
      <div className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-2.5">
        <div role="group" aria-label="Show" className="flex overflow-hidden rounded-md border border-line">
          {mode(false, 'What changed')}
          {mode(true, 'Whole configuration')}
        </div>
        {!whole && before.length > 0 && (
          <label className="flex items-center gap-2 text-sm">
            <span className="text-muted">since</span>
            <select value={from ?? before[0]?.id} onChange={(e) => setFrom(Number(e.target.value))} className="h-9 rounded-md border border-line bg-bg px-2 text-sm">
              {before.map((v) => (
                <option key={v.id} value={v.id}>
                  {formatTime(new Date(v.at), zone)}
                </option>
              ))}
            </select>
          </label>
        )}
        <span className="ml-auto flex gap-2">
          {whole && mayRead && (
            <Button size="sm" busy={original.isPending} onClick={() => (original.data ? original.reset() : original.mutate())}>
              {original.data ? 'Hide secrets' : 'Show secrets'}
            </Button>
          )}
          {whole && shown !== undefined && (
            <Button size="sm" onClick={() => saveFile(`${host.name}-${version.at.slice(0, 10)}.txt`, new Blob([shown], { type: 'text/plain;charset=utf-8' }))}>
              Download
            </Button>
          )}
        </span>
      </div>
      <FormError error={original.error} />
      <div tabIndex={0} role="group" aria-label="Text" className="min-h-0 flex-1 overflow-auto">
        {active.isError ? (
          <ErrorState error={active.error} what="the configuration" onRetry={() => void active.refetch()} />
        ) : whole && shown !== undefined ? (
          <WholeText text={shown} marked={new Set(newest ? broken.flatMap((b) => b.found.map((f) => f.line)) : [])} />
        ) : diff.data ? (
          diff.data.hunks.length > 0 ? (
            <DiffView hunks={diff.data.hunks} />
          ) : (
            <p className="px-5 py-8 text-center text-sm text-muted">Nothing changed between these two.</p>
          )
        ) : (
          <Loading />
        )}
      </div>
    </section>
  )
}

/** The rules this device breaks, with the lines. */
function Broken({ results, of }: { results: RuleResult[]; of: number }) {
  return (
    <section aria-label="Broken rules" className="rounded-xl border border-warn/50 bg-surface px-5 py-3 text-sm">
      <h3 className="mb-1.5 font-semibold">
        <span className="text-warn" aria-hidden>
          ▲
        </span>{' '}
        Breaks {results.length} of {of} rules
      </h3>
      <ul className="space-y-1.5">
        {results.map((r) => (
          <li key={r.id} className="grid gap-x-4 sm:grid-cols-[14rem_minmax(0,1fr)]">
            <span className="font-medium">{r.name}</span>
            <span className="min-w-0">
              {r.found.map((f) => (
                <span key={f.line} className="block">
                  <span className="text-muted">Line {f.line}</span> <code className="font-mono text-[13px] [overflow-wrap:anywhere]">{f.text}</code>
                </span>
              ))}
              {r.missing.map((m) => (
                <span key={m} className="block">
                  <span className="text-muted">Missing</span> <code className="font-mono text-[13px] [overflow-wrap:anywhere]">{m}</code>
                </span>
              ))}
            </span>
          </li>
        ))}
      </ul>
    </section>
  )
}

/** The device says it is another one than before. */
function NewKey({ host, config }: { host: number; config: HostConfig }) {
  const client = useQueryClient()
  const guard = useStepUp()
  const accept = useMutation({
    mutationFn: () => guard(() => api('POST', `/hosts/${host}/config/key`, { fingerprint: config.new_key?.fingerprint })),
    onSuccess: () => client.invalidateQueries({ queryKey: ['configs'] }),
  })
  const mayAccept = can(useMe(), 'credentials.manage')
  return (
    <section aria-label="Identity changed" className="space-y-3 rounded-xl border border-crit/50 bg-surface px-5 py-4 text-sm">
      <p>
        <strong className="font-semibold">This device has a new SSH key.</strong> That is normal after a replacement or a factory reset. Otherwise somebody may be in between. No password was sent.
      </p>
      <dl className="grid gap-x-4 gap-y-1 sm:grid-cols-[6rem_minmax(0,1fr)]">
        <dt className="text-muted">Before</dt>
        <dd className="break-all font-mono text-[13px]">{config.key?.fingerprint}</dd>
        <dt className="text-muted">Now</dt>
        <dd className="break-all font-mono text-[13px]">{config.new_key?.fingerprint}</dd>
      </dl>
      {mayAccept && (
        <Button busy={accept.isPending} onClick={() => accept.mutate()}>
          Accept the new key
        </Button>
      )}
      <FormError error={accept.error} />
    </section>
  )
}
