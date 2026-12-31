import { useState } from 'react'
import { can, useMe } from '../auth/session'
import { NewCredentialDialog } from '../credentials/NewCredentialDialog'
import { FormError } from '../feedback/FormError'
import { uptime } from '../system/health'
import { Button, Select } from '../ui'
import { Chip } from '../ui/Chip'
import { modelText, versionText, type Detected } from './devices'
import type { Detecting } from './use-detect'

interface DetectPanelProps {
  /** From `useDetect`. */
  detect: Detecting
  found: Detected | null
  /** Not everything that is added here speaks SNMP. */
  optional?: boolean
}

/** Asks a device what it is, and says so. */
export function DetectPanel({ detect, found, optional }: DetectPanelProps) {
  const me = useMe()
  const { usable, credential, setCredential, look, barred } = detect
  const [adding, setAdding] = useState(false)
  const manages = can(me, 'credentials.manage')
  const none = usable?.length === 0
  return (
    <div className="space-y-3">
      {optional && (
        <p className="text-sm">
          <strong className="font-medium">Read it over SNMP</strong> <span className="text-muted">if it can, such as a printer, switch, UPS or NAS. Leave this for anything else.</span>
        </p>
      )}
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
              value={credential}
              onChange={(e) => setCredential(e.target.value)}
              options={[{ value: '', label: 'The credential that works' }, ...(usable ?? []).map((c) => ({ value: String(c.id), label: c.name }))]}
            />
          </div>
          {/* Add host presses it on Enter in the address. */}
          <Button variant={found?.ok || optional ? 'secondary' : 'primary'} data-detect busy={look.isPending} disabled={!detect.ready} onClick={() => look.mutate()}>
            {found ? 'Look again' : 'Find out what it is'}
          </Button>
          {manages && (
            <Button onClick={() => setAdding(true)}>
              Add a credential
            </Button>
          )}
        </div>
      )}
      {none && manages && (
        <Button variant={optional ? 'secondary' : 'primary'} onClick={() => setAdding(true)}>
          Add a credential
        </Button>
      )}
      <div aria-live="polite" className="space-y-2 text-sm">
        {look.isPending && <p className="text-muted">Asking the device. This can take 20 seconds.</p>}
        {look.isError && <FormError error={look.error} shown={[]} />}
        {found?.ok && <About found={found} />}
        {barred && (
          <p role="alert" className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2">
            {barred} may not be used in this folder, so the device could not be read there. Choose another folder or credential{manages ? ', or allow it under Credentials' : ''}.
          </p>
        )}
        {found && !found.ok && <NoAnswer found={found} />}
      </div>
      {adding && (
        <NewCredentialDialog
          onClose={() => setAdding(false)}
          onSaved={(id) => {
            setAdding(false)
            setCredential(String(id))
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
          <span key={String(t)} className="break-words rounded bg-raised px-2.5 py-0.5 text-xs font-medium">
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
      {!found.answered && <p className="mt-1">Check that SNMP is turned on in the device and that it lets this Sentinel server ask. Many devices say nothing at all when the community or password is wrong.</p>}
    </div>
  )
}
