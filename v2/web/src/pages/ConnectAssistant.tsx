import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { MAY } from '../assistants/assistants'
import { AuthLayout } from '../auth/AuthLayout'
import { useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Button, Select, TextInput } from '../ui'

interface Asks {
  app: string
  /** A program on this computer. */
  here: boolean
  goes_to: string
  /** Assistants that sign in already. */
  known: string[]
  no: string
}

/** Where an app such as Claude sends an administrator: let it in or not. */
export function ConnectAssistant() {
  const [params] = useSearchParams()
  const me = useMe()
  const request = Object.fromEntries(params)
  const asks = useQuery({
    queryKey: ['assistant-asks', params.toString()],
    queryFn: () => api<Asks>('POST', '/assistants/sign-in/check', request),
    enabled: me.access.admin,
    staleTime: Infinity,
    retry: false,
  })
  const [typed, setTyped] = useState<string>()
  const [may, setMay] = useState('look')
  const allow = useMutation({
    mutationFn: (name: string) => api<{ location: string }>('POST', '/assistants/sign-in', { request, name, may_propose: may === 'propose' }),
    onSuccess: ({ location }) => window.location.assign(location),
  })
  if (!me.access.admin || asks.error)
    return (
      <AuthLayout
        title="Cannot connect"
        footer={
          <Link to="/" className="text-brand hover:underline">
            Go to Sentinel
          </Link>
        }
      >
        <p className="text-sm">{asks.error ? asks.error.message : 'Only an administrator can let an AI assistant in.'}</p>
      </AuthLayout>
    )
  if (!asks.data) return <Loading full />
  const { app, here, goes_to, known, no } = asks.data
  const name = typed ?? app
  const again = known.some((k) => k.toLowerCase() === name.trim().toLowerCase())
  return (
    <AuthLayout title={`Let ${app} in?`}>
      <form
        className="space-y-4 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          allow.mutate(name)
        }}
      >
        <p>
          {here ? 'A program on this computer' : <strong>{goes_to}</strong>} asks to connect to Sentinel. It gets its own access, not your account, and every change waits for your yes.
        </p>
        <TextInput label="Name" required maxLength={64} value={name} onChange={(e) => setTyped(e.target.value)} error={fieldError(allow.error, 'name')} help={again ? 'It is connected already. This connects it again.' : undefined} />
        <Select label="It may" value={may} onChange={(e) => setMay(e.target.value)} options={MAY} />
        <p className="text-muted">Go on only if you just started this yourself.</p>
        <FormError error={allow.error} shown={['name']} />
        <div className="flex gap-3">
          <Button className="flex-1" onClick={() => window.location.assign(no)}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" className="flex-1" busy={allow.isPending || allow.isSuccess}>
            Let it in
          </Button>
        </div>
      </form>
    </AuthLayout>
  )
}
