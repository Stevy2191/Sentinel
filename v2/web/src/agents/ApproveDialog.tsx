import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { folderPath, useFolders } from '../inventory/queries'
import { Picker } from '../list/Picker'
import type { Picked } from '../list/picking'
import { Button, Modal, Select, TextInput, useToast } from '../ui'
import { placeOf, reasonOf, type Agent } from './agents'

type Place = 'same' | 'new' | 'other'

const HOW = { token: 'its token was made for it', uuid: 'it is the same machine', mac: 'it has the same network card', name_address: 'it has the same name and address', name: 'it has the same name', address: 'it has the same address' }

/** Lets in an agent that waits: as a host that is there, or as a new one.
 * `asNew`: they said already that it is new. */
export function ApproveDialog({ agent, asNew, onClose }: { agent: Agent; asNew?: boolean; onClose: () => void }) {
  const client = useQueryClient()
  const toast = useToast()
  const guard = useStepUp()
  const folders = useFolders()
  const seems = agent.may_be
  const [place, setPlace] = useState<Place>(seems && !asNew ? 'same' : 'new')
  const [name, setName] = useState(agent.hostname)
  const [folder, setFolder] = useState('')
  const [host, setHost] = useState<Picked>()
  const at = place === 'same' ? seems?.host : place === 'other' ? host : undefined
  const save = useMutation({
    mutationFn: () => guard(() => api('POST', `/agents/${agent.id}/approve`, place === 'new' ? { folder_id: Number(folder || folders.data?.[0]?.id), name: name.trim() } : { host_id: at?.id })),
    onSuccess: async () => {
      toast.push({ kind: 'success', title: `${at?.name ?? name.trim()} is approved`, detail: 'It reports within a minute.' })
      await client.invalidateQueries()
      onClose()
    },
  })
  const choices: Array<[Place, string]> = [
    ...(seems ? [['same', `${seems.host.name}, because ${HOW[seems.by]}`] as [Place, string]] : []),
    ['new', 'A new host'],
    ['other', seems ? 'Another host' : 'A host that is in Sentinel already'],
  ]
  return (
    <Modal
      open
      onClose={onClose}
      title={`Approve ${agent.hostname || 'this server'}`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="approve-agent" busy={save.isPending} disabled={place === 'other' && !host}>
            Approve
          </Button>
        </>
      }
    >
      <form
        id="approve-agent"
        className="space-y-4 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <p>
          {reasonOf(agent.reason).long} {agent.os_name}
          {placeOf(agent) && <>, {placeOf(agent)}</>}. Approve it only if you know this server.
        </p>
        <fieldset className="space-y-2">
          <legend className="mb-2 font-medium">Which host is it?</legend>
          {choices.map(([key, label]) => (
            <label key={key} className="flex items-center gap-2">
              <input type="radio" name="place" checked={place === key} onChange={() => setPlace(key)} className="accent-primary" />
              {label}
            </label>
          ))}
        </fieldset>
        {place === 'new' && (
          <div className="grid gap-4 sm:grid-cols-2">
            <TextInput label="Name" required value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name')} />
            <Select label="Folder" value={folder || String(folders.data?.[0]?.id ?? '')} onChange={(e) => setFolder(e.target.value)} options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))} error={fieldError(save.error, 'folder_id')} />
          </div>
        )}
        {place === 'other' && <Picker of="hosts" label="Search hosts" picked={host ? [host] : []} most={1} onChange={([one]) => setHost(one)} />}
        {place !== 'new' && <p className="text-muted">If that host has an agent already, this one replaces it.</p>}
        <FormError error={save.error} shown={['name', 'folder_id']} />
      </form>
    </Modal>
  )
}
