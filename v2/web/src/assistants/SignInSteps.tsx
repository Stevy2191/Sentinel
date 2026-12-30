import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, TextInput } from '../ui'
import { copyText } from '../ui/copy'
import { ASSISTANTS_KEY } from './assistants'

/** How an app that signs in connects: it only needs the address. */
export function SignInSteps({ steps, address }: { steps: string; address: string | null }) {
  const client = useQueryClient()
  const [copied, setCopied] = useState<string>()
  const [other, setOther] = useState('')
  const save = useMutation({
    mutationFn: () => api('PUT', '/settings', { changes: { 'assistants.address': other.trim().replace(/\/(mcp\/?)?$/, '') || null } }),
    onSuccess: () => client.invalidateQueries({ queryKey: ASSISTANTS_KEY }),
  })
  return (
    <div className="space-y-3 text-sm">
      {address === null ? (
        <p>
          Sentinel does not know its own address yet. Set it under{' '}
          <Link to="/admin/settings" className="text-brand hover:underline">
            Settings
          </Link>{' '}
          first.
        </p>
      ) : (
        <>
          <code aria-label="Address" className="block select-all break-all rounded-md border border-line bg-bg p-3 font-mono">
            {address}
          </code>
          <div className="flex items-center gap-3">
            <Button size="sm" onClick={() => void copyText(address).then((ok) => setCopied(ok ? address : undefined))}>
              Copy
            </Button>
            <span role="status" className="text-muted">
              {copied === address && '✓ Copied'}
            </span>
          </div>
          <p className="text-muted">{steps} Sentinel then asks you whether to let it in.</p>
          {!address.startsWith('https://') && <p className="text-warn">This works only with an address that starts with https:// and that the internet can reach.</p>}
        </>
      )}
      <details>
        <summary className="cursor-pointer text-muted">Another address on the internet</summary>
        <form
          className="mt-3 space-y-3"
          onSubmit={(e) => {
            e.preventDefault()
            save.mutate()
          }}
        >
          <TextInput
            label="Address"
            type="url"
            placeholder="https://mcp.example.org"
            value={other}
            onChange={(e) => setOther(e.target.value)}
            help="If the internet reaches Sentinel by another name. Leave empty for Sentinel's own address."
            error={fieldError(save.error, 'assistants.address')}
          />
          <FormError error={save.error} shown={['assistants.address']} />
          <Button size="sm" type="submit" busy={save.isPending}>
            Save
          </Button>
        </form>
      </details>
    </div>
  )
}
