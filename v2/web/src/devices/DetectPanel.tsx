import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { useCredentialChoices, type ChosenFor } from '../credentials/credentials'
import { NewCredentialDialog } from '../credentials/NewCredentialDialog'
import { FormError } from '../feedback/FormError'
import { uptime } from '../system/health'
import { Button, Select } from '../ui'
import { Chip } from '../ui/Chip'
import { modelText, versionText, type Detected } from './devices'

interface DetectPanelProps {
  /** Where to look. Empty: nothing to look at yet. */
  address: string
  /** The folder it is or will be in: it decides which credentials fit. */
  folder: number | undefined
  found: Detected | null
  onFound: (found: Detected | null) => void
}

/** Asks a device what it is, and says so. */
export function DetectPanel({ address, folder, found, onFound }: DetectPanelProps) {
  const me = useMe()
  const at: ChosenFor = { folder }
  const choices = useCredentialChoices(at, folder !== undefined)
  const usable = choices.data?.filter((c) => c.allowed === 'yes')
  const [credential, setCredential] = useState('')
  const [adding, setAdding] = useState(false)
  const picked = usable?.some((c) => String(c.id) === credential) ? credential : ''
  const look = useMutation({
    mutationFn: () => api<Detected>('POST', '/devices/detect', { address, folder_id: folder, credential_ids: picked ? [Number(picked)] : [] }),
    onMutate: () => onFound(null),
    onSuccess: onFound,
  })
  const manages = can(me, 'credentials.manage')
  const none = usable?.length === 0
  return (
    <div className="space-y-3">
      {none ? (
        <p className="text-sm">
          Sentinel needs an SNMP user or community to read the device.{' '}
          {manages ? 'Add it once, and use it for all devices that share it.' : 'Ask an administrator to add one that may be used in this folder.'}
        </p>
      ) : (
        <div className="flex flex-wrap items-end gap-3">
          <div className="w-full sm:w-64">
            <Select
              label="Read it with"
              value={picked}
              onChange={(e) => {
                setCredential(e.target.value)
                onFound(null)
              }}
              options={[{ value: '', label: 'The credential that works' }, ...(usable ?? []).map((c) => ({ value: String(c.id), label: c.name }))]}
            />
          </div>
          {/* Add host presses it on Enter in the address. */}
          <Button variant={found?.ok ? 'secondary' : 'primary'} data-detect busy={look.isPending} disabled={!address || folder === undefined || !usable} onClick={() => look.mutate()}>
            {found ? 'Look again' : 'Find out what it is'}
          </Button>
          {manages && (
            <Button variant="ghost" onClick={() => setAdding(true)}>
              Add a credential
            </Button>
          )}
        </div>
      )}
      {none && manages && (
        <Button variant="primary" onClick={() => setAdding(true)}>
          Add a credential
        </Button>
      )}
      <div aria-live="polite" className="space-y-2 text-sm">
        {look.isPending && <p className="text-muted">Asking the device. This can take 20 seconds.</p>}
        {look.isError && <FormError error={look.error} shown={[]} />}
        {found?.ok && <About found={found} />}
        {found && !found.ok && <NoAnswer found={found} />}
      </div>
      {adding && (
        <NewCredentialDialog
          onClose={() => setAdding(false)}
          onSaved={(id) => {
            setAdding(false)
            setCredential(String(id))
            onFound(null)
          }}
        />
      )}
    </div>
  )
}

function About({ found }: { found: Detected }) {
  const { facts } = found
  const said = [modelText(facts), versionText(facts), facts.serial && `Serial ${facts.serial}`, facts.location, found.uptime_seconds !== null && `Up for ${uptime(found.uptime_seconds)}`].filter((t) => !!t)
  return (
    <>
      <p className="flex flex-wrap items-center gap-2">
        <Chip kind="ok">✓ It answers{found.credential && ` to ${found.credential.name}`}</Chip>
        {said.map((t) => (
          <span key={String(t)} className="break-words rounded-full bg-raised px-2.5 py-0.5 text-xs font-medium">
            {t}
          </span>
        ))}
      </p>
      {!facts.model && found.description && <p className="line-clamp-2 break-words text-muted">It says: {found.description}</p>}
    </>
  )
}

function NoAnswer({ found }: { found: Detected }) {
  return (
    <div role="alert" className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2">
      <p className="font-medium">{found.message}</p>
      {found.tried.length > 1 && (
        <ul className="mt-1 list-inside list-disc">
          {found.tried.map((t) => (
            <li key={t.id}>
              {t.name}: {t.error}
            </li>
          ))}
        </ul>
      )}
      <p className="mt-1">Check that SNMP is turned on in the device and that it lets this Sentinel server ask. Many devices say nothing at all when the community or password is wrong.</p>
    </div>
  )
}
