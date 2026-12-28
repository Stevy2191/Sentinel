import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { Picker } from '../list/Picker'
import type { Picked } from '../list/picking'
import { Button, Popover } from '../ui'
import { failing, type Credential, type TestReply } from './credentials'

interface Props {
  /** The saved one, if it is. */
  saved?: Credential
  /** What is in the form, when that is not saved. */
  input?: object
}

/** Tries a credential on a host's device, before it is saved too. */
export function TestCredential({ saved, input }: Props) {
  const client = useQueryClient()
  const guard = useStepUp()
  const [host, setHost] = useState<Picked>()
  const body = { host_id: host?.id, credential_id: saved?.id, credential: input }
  const now = JSON.stringify(body)
  const test = useMutation({
    mutationFn: (sent: string) => guard(() => api<TestReply>('POST', '/credentials/test', JSON.parse(sent))),
    onSuccess: () => client.invalidateQueries({ queryKey: ['credentials'], exact: true }),
  })
  // What was typed since is not what was tried.
  const current = test.variables === now
  const got = current ? test.data : undefined
  const failed = saved && failing(saved)
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <Popover label={<span className="max-w-60 truncate">{host?.name ?? 'Choose a host'}</span>} title="Host to test on" align="left">
          {(close) => (
            <Picker
              of="hosts"
              label="Search hosts"
              picked={[]}
              most={1}
              onChange={([one]) => {
                setHost(one)
                close()
              }}
            />
          )}
        </Popover>
        <Button disabled={!host} busy={test.isPending} onClick={() => test.mutate(now)}>
          Test
        </Button>
      </div>
      <div role="status">
        {got && (
          <div className={got.ok ? 'rounded-lg bg-ok/15 px-4 py-2.5 text-sm' : 'rounded-lg bg-crit/15 px-4 py-2.5 text-sm'}>
            <p className={got.ok ? 'font-medium text-ok' : 'font-medium text-crit'}>
              <span aria-hidden>{got.ok ? '✓' : '✕'}</span> {got.message}
            </p>
            {got.ok && <p className="mt-1 break-words">{[got.name, got.description].filter(Boolean).join(' · ')}</p>}
            <p className="mt-1 text-muted">
              {got.address}
              {got.time_ms !== null && ` · ${Math.round(got.time_ms)} ms`}
            </p>
          </div>
        )}
      </div>
      {!current && failed && (
        <p className="break-words text-sm text-warn">
          <span aria-hidden>▲</span> The last try{failed.host && ` on ${failed.host.name}`} failed: {failed.error}
        </p>
      )}
      {current && <FormError error={test.error} />}
    </div>
  )
}
