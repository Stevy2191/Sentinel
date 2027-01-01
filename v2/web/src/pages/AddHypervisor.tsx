import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { flushSync } from 'react-dom'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { webUrl } from '../add/whats'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { PageHeader } from '../app/PageHeader'
import { FormError } from '../feedback/FormError'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { FolderPicker } from '../folders/FolderPicker'
import { helpPath } from '../help/data'
import { useFolders } from '../inventory/queries'
import { count } from '../system/health'
import { Time } from '../time/Time'
import { Button, Card, PasswordInput, TextInput, buttonClass, useToast } from '../ui'
import { Chip } from '../ui/Chip'
import { copyText } from '../ui/copy'
import { APPS, type VirtFound } from '../virt/virt'

const COMMANDS = `pveum user add sentinel@pve --comment "Sentinel, read only"
pveum acl modify / --users sentinel@pve --roles PVEAuditor
pveum user token add sentinel@pve monitoring --privsep 0`

/** Where a hypervisor is and how to get in, and what Sentinel found there. */
export function AddHypervisor({ back }: { back: string }) {
  const navigate = useNavigate()
  const toast = useToast()
  const client = useQueryClient()
  const [saved, setSaved] = useState(false)
  const [params] = useSearchParams()
  const folders = useFolders()
  const [app] = APPS
  const [url, setUrl] = useState('')
  const [id, setId] = useState('')
  const [secret, setSecret] = useState('')
  const [trusted, setTrusted] = useState<string | null>(null)
  /** The single node is that host: a person said yes or no. */
  const [isHost, setIsHost] = useState<boolean | null>(null)
  const [folder, setFolder] = useState(params.get('folder') ?? '')
  const folderId = folder ? Number(folder) : folders.data?.[0]?.id
  const settings = { app: app.id, url: webUrl(url), token_id: id.trim() }
  const look = useMutation({
    mutationFn: (fingerprint: string | null) => api<VirtFound>('POST', '/virtualization/test', { ...settings, fingerprint, token: secret }),
    onSuccess: (_, fingerprint) => setTrusted(fingerprint),
  })
  const found = look.data
  const save = useMutation({
    mutationFn: () => api('POST', '/virtualization', { ...settings, fingerprint: trusted, token: secret, folder_id: folderId, host_id: isHost ? found?.node_same?.id : undefined }),
    onSuccess: async () => {
      void client.invalidateQueries()
      toast.push({ kind: 'success', title: `${found?.name ?? app.name} was added` })
      flushSync(() => setSaved(true))
      await navigate('/virtualization?tab=machines', { replace: true })
    },
  })
  const again = () => {
    look.reset()
    save.reset()
    setTrusted(null)
    setIsHost(null)
  }
  const cert = found?.certificate
  return (
    <form
      className="grid gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        if (found?.ok && (!found.node_same || isHost !== null)) save.mutate()
        else if (found?.ok) return
        else look.mutate(null)
      }}
    >
      <PageHeader
        title="Add a hypervisor"
        actions={
          <Link to={back} className={buttonClass('secondary')}>
            Monitor something else
          </Link>
        }
      />
      <UnsavedGuard query dirty={!saved && (url !== '' || secret !== '')} />
      <div className="grid items-start gap-5 xl:grid-cols-[3fr_2fr]">
        <Card title="1. Make a read-only account in Proxmox">
          <p className="mb-3 text-sm text-muted">In Proxmox, choose a node, then Shell, and paste this. In a cluster, one node is enough.</p>
          <pre className="overflow-x-auto rounded-md border border-line bg-bg px-3.5 py-3 font-mono text-[13px] leading-6">{COMMANDS}</pre>
          <div className="mt-3 flex flex-wrap items-center gap-4 text-sm">
            <Button size="sm" onClick={() => void copyText(COMMANDS)}>
              Copy
            </Button>
            <span className="text-muted">It can read everything and change nothing. The last line shows the token’s secret once.</span>
          </div>
        </Card>
        <Card title="2. Connect">
          <div className="grid gap-4">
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
              help="Any node of the cluster. If it is down, Sentinel asks the others."
              error={fieldError(look.error, 'url')}
            />
            <TextInput
              label="Token ID"
              required
              autoCapitalize="none"
              spellCheck={false}
              value={id}
              onChange={(e) => {
                setId(e.target.value)
                again()
              }}
              placeholder="sentinel@pve!monitoring"
              error={fieldError(look.error, 'token_id')}
            />
            <PasswordInput
              label="Secret"
              required
              autoComplete="off"
              value={secret}
              onChange={(e) => {
                setSecret(e.target.value)
                again()
              }}
              error={fieldError(look.error, 'token')}
            />
            {!found?.ok && !cert && (
              <div>
                <Button variant="primary" type="submit" busy={look.isPending}>
                  Connect
                </Button>
              </div>
            )}
            <div className="grid gap-3 empty:hidden" aria-live="polite">
              <FormError error={look.error} shown={['url', 'token_id', 'token']} />
              {found && !found.ok && !cert && (
                <p role="alert" className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-sm">
                  {found.message}
                </p>
              )}
              {cert && !found.ok && (
                <div role="alert" className="grid gap-3 rounded-md border border-warn/40 bg-warn/10 px-3.5 py-3 text-sm">
                  <p>
                    <strong className="font-semibold">Is this your Proxmox?</strong> It made its certificate itself, so nobody else vouches for it. Compare this fingerprint with the one in Proxmox under the node, System, Certificates.
                  </p>
                  <p className="break-all font-mono text-[13px]">{cert.fingerprint}</p>
                  <p className="text-muted">
                    {cert.subject}, ends <Time at={cert.ends_at} />
                  </p>
                  <div>
                    <Button variant="primary" busy={look.isPending} onClick={() => look.mutate(cert.fingerprint)}>
                      It is the same, connect
                    </Button>
                  </div>
                </div>
              )}
              {found?.ok && (
                <p className="flex flex-wrap items-center gap-2 text-sm">
                  <Chip kind="ok">✓ Connected</Chip>
                  <strong className="font-semibold">{found.name}</strong>
                  <span className="text-muted">
                    {app.name} {found.version}
                  </span>
                </p>
              )}
              {found?.ok && found.can_change && <p className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-sm">This token can also change things in {app.name}. Sentinel only reads, but one that can only read is safer.</p>}
            </div>
            <Link to={helpPath('virtualization')} className="text-sm text-brand hover:underline">
              Help with the account
            </Link>
          </div>
        </Card>
      </div>
      {found?.ok && (
        <Card title={`3. ${count(found.nodes, 'node')} and ${count(found.machines, 'machine')}`}>
          <div className="grid items-start gap-6 xl:grid-cols-[3fr_2fr]">
            <ul className="grid gap-3 text-sm sm:grid-cols-3">
              <Group many={found.here} title="Already in Sentinel" about="They keep their checks and history. Nothing is added twice." />
              <Group many={found.same} title="Maybe the same" about="Only the name or address matches. You decide after saving." />
              <Group many={found.fresh} title="Not in Sentinel yet" about="You choose which to add after saving." />
            </ul>
            <div className="grid gap-4">
              {found.node_same && (
                <fieldset className="grid gap-2 text-sm">
                  <legend className="mb-2 font-medium">
                    Is {found.name} the host {found.node_same.name}?
                  </legend>
                  {[true, false].map((yes) => (
                    <label key={String(yes)} className="flex items-center gap-2">
                      <input type="radio" name="is-host" className="h-4 w-4 accent-brand" checked={isHost === yes} onChange={() => setIsHost(yes)} />
                      {yes ? 'Yes, the same' : 'No, it is another one'}
                    </label>
                  ))}
                </fieldset>
              )}
              <FolderPicker folders={folders.data} value={String(folderId ?? '')} onChange={setFolder} help="For the cluster, and for nodes that are not in Sentinel yet." error={fieldError(save.error, 'folder_id')} />
              <FormError error={save.error} shown={['folder_id']} />
              <div className="flex justify-end">
                <Button variant="primary" type="submit" busy={save.isPending} disabled={!!found.node_same && isHost === null}>
                  Save
                </Button>
              </div>
            </div>
          </div>
        </Card>
      )}
    </form>
  )
}

function Group({ many, title, about }: { many: number; title: string; about: string }) {
  return (
    <li className="rounded-lg border border-line px-4 py-3">
      <span className="block text-2xl font-semibold tabular-nums">{many}</span>
      <span className="block font-medium">{title}</span>
      <span className="mt-1 block text-muted">{about}</span>
    </li>
  )
}
