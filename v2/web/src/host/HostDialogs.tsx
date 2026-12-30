import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api } from '../api/client'
import type { Server } from '../agents/server'
import { Uninstall } from '../agents/Uninstall'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, Modal, Select, TextInput, useToast } from '../ui'
import type { Host } from './host'
import { fromDraft, toDraft } from './host-draft'
import { HostFields } from './HostFields'
import { PushUrlsDialog } from '../service/PushUrlsDialog'
import type { Service } from '../service/service'

interface DialogProps {
  host: Host
  onClose: () => void
}

/** Name, address, folder, host check, notes and links. */
export function EditHostDialog({ host, onClose }: DialogProps) {
  const client = useQueryClient()
  const folders = useFolders()
  const [draft, setDraft] = useState(() => toDraft(host))
  const [folder, setFolder] = useState(String(host.folder_id))
  const save = useMutation({
    mutationFn: async () => {
      await api('PUT', `/hosts/${host.id}`, fromDraft(draft))
      if (Number(folder) !== host.folder_id) await api('POST', `/hosts/${host.id}/move`, { folder_id: Number(folder) })
    },
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Edit ${host.name}`}
      size="lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="edit-host" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="edit-host"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <HostFields value={draft} onChange={setDraft} error={save.error} />
        <Select
          label="Folder"
          value={folder}
          onChange={(e) => setFolder(e.target.value)}
          options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))}
          help="It takes its settings and tags from here."
        />
        <FormError error={save.error} shown={['name', 'kind', 'address', 'dns_name', 'addresses', 'check_mode', 'check_port', 'check_target', 'notes', 'links']} />
      </form>
    </Modal>
  )
}

type Made = Host & { services: Service[] }

/** A new host with the same setup, services included. */
export function CloneHostDialog({ host, onClose }: DialogProps) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const [name, setName] = useState('')
  const [address, setAddress] = useState('')
  const [dns, setDns] = useState('')
  const [made, setMade] = useState<Made | null>(null)
  const finish = async (made: Made) => {
    const paused = made.services.filter((s) => s.state === 'paused').length
    toast.push({
      kind: 'success',
      title: `${made.name} was added`,
      detail: paused ? `${paused === 1 ? 'One of its services is' : `${paused} of its services are`} paused: open it to see why.` : undefined,
    })
    onClose()
    await navigate(`/hosts/${made.id}`)
  }
  const clone = useMutation({
    mutationFn: () => api<Made>('POST', `/hosts/${host.id}/clone`, { name: name.trim(), address: address.trim() || null, dns_name: dns.trim() || null }),
    onSuccess: async (made) => {
      await client.invalidateQueries()
      // A push check's address shows this once.
      if (made.services.some((s) => s.push?.path)) setMade(made)
      else await finish(made)
    },
  })
  if (made) return <PushUrlsDialog name={made.name} services={made.services} onDone={() => void finish(made)} />
  return (
    <Modal
      open
      onClose={onClose}
      title={`Clone ${host.name}`}
      description="The new host gets the same folder, services, triggers, settings, tags, notes and links. Checks that name this host’s address check the new one’s."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="clone-host" busy={clone.isPending}>
            Clone
          </Button>
        </>
      }
    >
      <form
        id="clone-host"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          clone.mutate()
        }}
      >
        <TextInput label="Name" required value={name} onChange={(e) => setName(e.target.value)} error={fieldError(clone.error, 'name')} />
        <TextInput label="IP address" value={address} onChange={(e) => setAddress(e.target.value)} error={fieldError(clone.error, 'address')} />
        <TextInput label="DNS name" value={dns} onChange={(e) => setDns(e.target.value)} error={fieldError(clone.error, 'dns_name')} />
        <FormError error={clone.error} shown={['name', 'address', 'dns_name']} />
      </form>
    </Modal>
  )
}

/** Deleting takes the host's services, graphs and history along. */
export function DeleteHostDialog({ host, services, agent, onClose }: DialogProps & { services: number; agent?: Server | null }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/hosts/${host.id}`),
    onSuccess: async () => {
      onClose()
      await navigate('/hosts')
      client.removeQueries({ queryKey: ['host', host.id] })
      await client.invalidateQueries()
      toast.push({ kind: 'success', title: `${host.name} was deleted` })
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Delete ${host.name}?`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate()}>
            Delete host
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        <p>
          This also deletes {services === 0 ? 'its' : services === 1 ? 'its service, and the' : `its ${services} services, and their`} graphs and settings. It cannot be undone. Past problems are kept under its name.
        </p>
        {agent && (
          <div className="rounded-md border border-warn/40 bg-warn/10 p-3">
            <Uninstall os={agent.os} osName={agent.os_name}>
              {agent.silent ? 'It has an agent, which may still be installed.' : 'An agent runs on it.'} Uninstall it on the server too. Otherwise it comes back and waits for your approval.
            </Uninstall>
          </div>
        )}
        <p className="text-muted">To stop checking it for a while, pause or disable it instead.</p>
        <FormError error={remove.error} />
      </div>
    </Modal>
  )
}
