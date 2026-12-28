import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { folderPath, type Folder } from '../inventory/queries'
import { pair } from '../map/geo'
import { Button, Checkbox, Field, Modal, Select, TextInput, useToast } from '../ui'
import { AddressField } from './AddressField'
import { moveTargets } from './tree'

const ROOT = 1

interface FormProps {
  folders: Folder[]
  /** The folder to change; none for a new one. */
  folder?: Folder
  /** Where a new one starts out. */
  parent?: Folder
  site: boolean
  onClose: () => void
}

/** A new folder or site, or changes to one. */
export function FolderDialog({ folders, folder, parent, site, onClose }: FormProps) {
  const client = useQueryClient()
  const navigate = useNavigate()
  // A site cannot be inside another, so offer only folders outside one.
  const places = (isSite: boolean) => folders.filter((f) => !isSite || f.site_id === null)
  const [isSite, setIsSite] = useState(site)
  const [into, setInto] = useState(() => String(places(site).some((f) => f.id === parent?.id) ? parent?.id : (places(site)[0]?.id ?? ROOT)))
  const [name, setName] = useState(folder?.name ?? '')
  const [notes, setNotes] = useState(folder?.notes ?? '')
  const [address, setAddress] = useState(folder?.site?.address ?? '')
  const [latitude, setLatitude] = useState(String(folder?.site?.latitude ?? ''))
  const [longitude, setLongitude] = useState(String(folder?.site?.longitude ?? ''))
  const [networks, setNetworks] = useState(folder?.site?.networks.join('\n') ?? '')
  const what = isSite ? 'site' : 'folder'
  const save = useMutation({
    mutationFn: () => {
      const body = {
        name,
        notes,
        site: isSite ? { address: address.trim() || null, latitude: degrees(latitude), longitude: degrees(longitude), networks: networks.split(/[\s,]+/).filter(Boolean) } : null,
      }
      return folder ? api<Folder>('PUT', `/folders/${folder.id}`, body) : api<Folder>('POST', '/folders', { parent_id: Number(into), ...body })
    },
    onSuccess: async (saved) => {
      await client.invalidateQueries()
      onClose()
      if (!folder) await navigate(`?folder=${saved.id}`)
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={folder ? `Edit ${folder.name}` : `New ${what}`}
      description={!folder && isSite ? 'A site is a folder that stands for a place, such as HQ or a data center.' : undefined}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="folder" busy={save.isPending}>
            {folder ? 'Save' : `Add ${what}`}
          </Button>
        </>
      }
    >
      <form
        id="folder"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <TextInput label="Name" required maxLength={128} value={name} onChange={(e) => setName(e.target.value)} error={fieldError(save.error, 'name')} />
        {!folder && (
          <Select
            label="Inside"
            value={into}
            onChange={(e) => setInto(e.target.value)}
            options={places(isSite).map((f) => ({ value: String(f.id), label: folderPath(f) }))}
            error={fieldError(save.error, 'parent_id')}
          />
        )}
        {folder && folder.id !== ROOT && <Checkbox label="This is a site" help="A place, such as HQ. Its details below are cleared if you turn this off." checked={isSite} onChange={(e) => setIsSite(e.target.checked)} />}
        {isSite && (
          <>
            <AddressField
              value={address}
              onChange={setAddress}
              onPosition={(lat, lon) => {
                setLatitude(String(lat))
                setLongitude(String(lon))
              }}
              error={fieldError(save.error, 'address')}
            />
            <div className="grid gap-4 sm:grid-cols-2">
              <TextInput
                label="Latitude"
                inputMode="decimal"
                value={latitude}
                onChange={(e) => {
                  const both = pair(e.target.value)
                  setLatitude(both?.[0] ?? e.target.value)
                  if (both) setLongitude(both[1])
                }}
                help="Such as 29.76, for the map of sites."
                error={fieldError(save.error, 'latitude')}
              />
              <TextInput label="Longitude" inputMode="decimal" value={longitude} onChange={(e) => setLongitude(e.target.value)} help="West is below zero." error={fieldError(save.error, 'longitude')} />
            </div>
            <Area label="Networks" rows={3} value={networks} onChange={setNetworks} help="One per line, such as 10.20.0.0/16." error={fieldError(save.error, 'networks')} />
          </>
        )}
        <details open={folder ? notes !== '' : false}>
          <summary className="cursor-pointer text-sm text-brand">Advanced</summary>
          <div className="mt-3 space-y-4">
            <Area label="Notes" rows={4} value={notes} onChange={setNotes} help="Markdown works here." error={fieldError(save.error, 'notes')} />
          </div>
        </details>
        <FormError error={save.error} shown={['name', 'parent_id', 'address', 'networks', 'latitude', 'longitude', 'notes']} />
      </form>
    </Modal>
  )
}

/** Not a number becomes text, which the server refuses with a reason. */
function degrees(text: string): number | string | null {
  const t = text.trim()
  if (t === '') return null
  return Number.isFinite(Number(t)) ? Number(t) : t
}

function Area({ label, rows, value, onChange, help, error }: { label: string; rows: number; value: string; onChange: (v: string) => void; help: string; error?: string }) {
  return (
    <Field label={label} help={help} error={error}>
      {({ id, describedBy, invalid }) => (
        <textarea
          id={id}
          rows={rows}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          aria-describedby={describedBy}
          aria-invalid={invalid || undefined}
          className={`w-full rounded-md border bg-bg px-3 py-2 text-sm ${invalid ? 'border-crit' : 'border-line'}`}
        />
      )}
    </Field>
  )
}

/** Moves a folder with everything in it. */
export function MoveFolderDialog({ folders, folder, onClose }: { folders: Folder[]; folder: Folder; onClose: () => void }) {
  const client = useQueryClient()
  const targets = moveTargets(folders, folder)
  const [into, setInto] = useState(String(targets[0]?.id ?? ''))
  const move = useMutation({
    mutationFn: () => api('POST', `/folders/${folder.id}/move`, { parent_id: Number(into) }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Move ${folder.name}`}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={move.isPending} disabled={targets.length === 0} onClick={() => move.mutate()}>
            Move
          </Button>
        </>
      }
    >
      <div className="space-y-4 text-sm">
        {targets.length === 0 ? (
          <p>There is no other folder it can go into. A site cannot be inside another site.</p>
        ) : (
          <>
            <Select label="Into" value={into} onChange={(e) => setInto(e.target.value)} options={targets.map((f) => ({ value: String(f.id), label: folderPath(f) }))} />
            <p className="text-muted">Everything inside moves along. Its hosts then take the settings and tags of the new place, unless they are set on this folder or on the host.</p>
          </>
        )}
        <FormError error={move.error} />
      </div>
    </Modal>
  )
}

export function DeleteFolderDialog({ folder, onClose }: { folder: Folder; onClose: () => void }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const toast = useToast()
  const remove = useMutation({
    mutationFn: () => api('DELETE', `/folders/${folder.id}`),
    onSuccess: async () => {
      onClose()
      await navigate(folder.parent_id === null ? '?' : `?folder=${folder.parent_id}`)
      await client.invalidateQueries()
      toast.push({ kind: 'success', title: `${folder.name} was deleted` })
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Delete ${folder.name}?`}
      size="sm"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate()}>
            Delete {folder.site ? 'site' : 'folder'}
          </Button>
        </>
      }
    >
      <div className="space-y-3 text-sm">
        <p>Its settings, tags and notes go too. Only an empty folder can be deleted.</p>
        <FormError error={remove.error} />
      </div>
    </Modal>
  )
}
