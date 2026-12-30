import { useState } from 'react'
import { flushSync } from 'react-dom'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { errorOf } from '../add/picks'
import { webUrl } from '../add/whats'
import { api, ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { PageHeader } from '../app/PageHeader'
import { offerKey, recommended } from '../devices/devices'
import { OfferList } from '../devices/OfferList'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { helpPath } from '../help/data'
import type { Host } from '../host/host'
import { folderPath, useFolders } from '../inventory/queries'
import { APPS, factsText, hostOf, toChoose, toMediaChecks, type MediaFound } from '../media/media'
import { Button, Card, Checkbox, PasswordInput, Select, TextInput, buttonClass, cx, useToast } from '../ui'
import { Chip } from '../ui/Chip'

/** Where a media server is and with which key, what it says, and then what to
 * watch. `back`: to the other things that can be added. */
export function AddMedia({ back }: { back: string }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const [params] = useSearchParams()
  const folders = useFolders()
  const [app, setApp] = useState(APPS[0])
  const [url, setUrl] = useState('')
  const [token, setToken] = useState('')
  const [verify, setVerify] = useState(true)
  const [name, setName] = useState<string | null>(null)
  const [folder, setFolder] = useState(params.get('folder') ?? '')
  const [chosen, setChosen] = useState<Set<string>>(new Set())
  const [saved, setSaved] = useState(false)
  const folderId = folder ? Number(folder) : folders.data?.[0]?.id
  const at = hostOf(webUrl(url))
  const shownName = name ?? (at.name || app.name)

  const look = useMutation({
    mutationFn: () => api<MediaFound>('POST', '/media/test', { app: app.id, url: webUrl(url), tls_verify: verify, token }),
    onSuccess: (found) => setChosen(recommended(found.offers)),
  })
  const found = look.data
  const offers = toChoose(found?.offers ?? [])
  const going = offers.filter((o) => chosen.has(offerKey(o.params)))
  const save = useMutation({
    mutationFn: () =>
      api<Host>('POST', '/hosts', {
        folder_id: folderId,
        name: shownName.trim(),
        kind: 'device',
        address: at.address,
        dns_name: at.dns_name,
        // That it answers is a check of its own.
        check_mode: 'none',
        links: [{ url: webUrl(url), title: app.name }],
        services: toMediaChecks(going, token),
      }),
    onSuccess: async (host) => {
      void client.invalidateQueries()
      toast.push({ kind: 'success', title: `${host.name} was added`, detail: 'First results show here in about a minute.' })
      flushSync(() => setSaved(true))
      await navigate(`/hosts/${host.id}`, { replace: true })
    },
  })
  /** What was found was found with other settings. */
  const again = () => {
    look.reset()
    save.reset()
  }
  const wrong = going.filter((_, n) => errorOf(save.error, n)).map((o) => o.name)
  const shown = save.error instanceof ApiError ? Object.keys(save.error.fields).filter((f) => ['name', 'folder_id'].includes(f) || f.startsWith('services.')) : []
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  const facts = factsText(found?.offers ?? [])
  return (
    <form
      className="grid gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        if (found?.ok) save.mutate()
        else look.mutate()
      }}
    >
      <PageHeader
        title="Add a media server"
        actions={
          <Link to={back} className={buttonClass('secondary')}>
            Monitor something else
          </Link>
        }
      />
      <UnsavedGuard query dirty={!saved && (url !== '' || token !== '')} />
      {APPS.length > 1 && (
        <Card title="Which one?">
          <ul aria-label="Media servers" className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
            {APPS.map((a) => (
              <li key={a.id}>
                <button
                  type="button"
                  aria-pressed={a.id === app.id}
                  className={cx('w-full rounded-lg border px-4 py-3 text-left font-medium hover:border-brand', a.id === app.id ? 'border-brand bg-raised' : 'border-line')}
                  onClick={() => {
                    setApp(a)
                    again()
                  }}
                >
                  {a.name}
                </button>
              </li>
            ))}
          </ul>
        </Card>
      )}
      <Card title={APPS.length > 1 ? 'Address and key' : `${app.name}: address and key`}>
        <div className="grid gap-4 sm:grid-cols-2">
          <TextInput
            label="Address"
            required
            autoFocus
            autoCapitalize="none"
            spellCheck={false}
            value={url}
            onChange={(e) => {
              setUrl(e.target.value)
              again()
            }}
            placeholder={app.example}
            help="As in your browser. http:// works only inside your own network."
            error={fieldError(look.error, 'url')}
          />
          <PasswordInput
            label="API key"
            required
            autoComplete="off"
            value={token}
            onChange={(e) => {
              setToken(e.target.value)
              again()
            }}
            error={fieldError(look.error, 'token')}
          />
        </div>
        <p className="mt-3 text-sm text-muted">
          {app.key.before} <strong className="font-mono font-semibold text-fg">{app.key.permission}</strong>. {app.key.after}{' '}
          <Link to={helpPath('media-servers')} className="text-brand hover:underline">
            How to make the key
          </Link>
        </p>
        <details className="mt-4">
          <summary className="cursor-pointer text-sm font-medium">Advanced</summary>
          <div className="mt-3">
            <Checkbox
              label="Check its certificate"
              help="Turn this off only for a certificate you made yourself: then nobody checks that the key goes to the right server."
              checked={verify}
              onChange={(e) => {
                setVerify(e.target.checked)
                again()
              }}
            />
          </div>
        </details>
        <div className="mt-4 space-y-3" aria-live="polite">
          {!found?.ok && (
            <Button variant="primary" type="submit" busy={look.isPending}>
              Connect
            </Button>
          )}
          <FormError error={look.error} shown={['url', 'token']} />
          {found && !found.ok && (
            <p role="alert" className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-sm">
              {found.message}
            </p>
          )}
          {found?.ok && (
            <p className="flex flex-wrap items-center gap-2 text-sm">
              <Chip kind="ok">✓ Connected</Chip>
              <strong className="break-words font-semibold">
                {app.name} {found.version}
              </strong>
              {facts && <span className="text-muted">{facts}</span>}
              {found.read_only && <span className="text-muted">This key can only read.</span>}
            </p>
          )}
          {found?.ok && found.read_only === false && <Note>This key can also change things in {app.name}. Sentinel only reads, but a key that can only read is safer.</Note>}
          {found?.ok && found.in_the_open && <Note>The address has no https://, so the key goes through your network without encryption.</Note>}
          {!!found?.missing.length && <Note>It did not say everything this time: {found.missing.join(', ')}.</Note>}
        </div>
      </Card>
      {found?.ok && (
        <div className="grid items-start gap-5 xl:grid-cols-[3fr_2fr]">
          <Card title="What should Sentinel watch?" detail="the recommended ones are checked">
            <OfferList offers={offers} chosen={chosen} onChange={setChosen} />
            <p className="mt-4 text-sm text-muted">Streams, bandwidth and the size of each library always have a graph. Everything can be changed later.</p>
          </Card>
          <Card title="Where it goes">
            <div className="space-y-4">
              <TextInput label="Name" required value={shownName} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name') ?? taken} />
              <Select
                label="Folder"
                value={String(folderId ?? '')}
                onChange={(e) => setFolder(e.target.value)}
                options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))}
                help="It takes its settings and who gets its alerts from here."
                error={fieldError(save.error, 'folder_id')}
              />
              {!taken && <FormError error={save.error} shown={shown} />}
              {wrong.length > 0 && (
                <p role="alert" className="text-sm text-crit">
                  This could not be added: {wrong.join(', ')}. Nothing was added yet.
                </p>
              )}
              <div className="flex justify-end">
                <Button variant="primary" type="submit" busy={save.isPending}>
                  Save
                </Button>
              </div>
            </div>
          </Card>
        </div>
      )}
    </form>
  )
}

function Note({ children }: { children: React.ReactNode }) {
  return <p className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-sm">{children}</p>
}
