import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { ShownOnce } from '../feedback/ShownOnce'
import { Button, Modal, Select, TextInput } from '../ui'
import { ASSISTANTS_KEY, CONNECT_APPS, howToConnect, MAY, SIGN_IN_APPS, type ConnectApp } from './assistants'
import { SignInSteps } from './SignInSteps'

/** How an assistant connects with its new key. */
export function ConnectCommand({ name, address, secret, app: first = 'claude-code', onClose }: { name: string; address: string; secret: string; app?: ConnectApp; onClose: () => void }) {
  const [app, setApp] = useState(first)
  const how = howToConnect(app, address, secret)
  return (
    <ShownOnce
      title={`Connect ${name}`}
      label={how.label}
      secret={how.text}
      onClose={onClose}
      choice={<Select label="App" value={app} onChange={(e) => setApp(e.target.value as ConnectApp)} options={CONNECT_APPS} />}
    >
      {how.steps}
    </ShownOnce>
  )
}

/** Adds an assistant with its own key, and shows how it connects. An app that
 * signs in adds itself. */
export function Connect({ address, internet, onClose }: { address: string; internet: string | null; onClose: () => void }) {
  const client = useQueryClient()
  const [app, setApp] = useState<string>('claude')
  const [name, setName] = useState('Claude')
  const [may, setMay] = useState('look')
  const make = useMutation({
    mutationFn: () => api<{ key: string }>('POST', '/assistants', { name, may_propose: may === 'propose' }),
    onSuccess: () => client.invalidateQueries({ queryKey: ASSISTANTS_KEY }),
    gcTime: 0,
  })
  if (make.data) return <ConnectCommand name={name} address={address} secret={make.data.key} app={app as ConnectApp} onClose={onClose} />
  const choice = <Select label="App" value={app} onChange={(e) => setApp(e.target.value)} options={[...SIGN_IN_APPS, ...CONNECT_APPS]} />
  const signsIn = SIGN_IN_APPS.find((a) => a.value === app)
  if (signsIn)
    return (
      <Modal
        open
        onClose={onClose}
        title="Connect an assistant"
        description="It gets its own access, not your account."
        footer={
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        }
      >
        <div className="space-y-4">
          {choice}
          <SignInSteps steps={signsIn.steps} address={internet} />
        </div>
      </Modal>
    )
  return (
    <Modal
      open
      onClose={onClose}
      title="Connect an assistant"
      description="It gets its own key, not your account."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="connect-assistant" busy={make.isPending}>
            Connect
          </Button>
        </>
      }
    >
      <form
        id="connect-assistant"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          make.mutate()
        }}
      >
        {choice}
        <TextInput label="Name" required maxLength={64} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(make.error, 'name')} />
        <Select label="It may" value={may} onChange={(e) => setMay(e.target.value)} options={MAY} />
        <FormError error={make.error} shown={['name']} />
      </form>
    </Modal>
  )
}
