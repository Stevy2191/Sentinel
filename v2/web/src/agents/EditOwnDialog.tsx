import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api, ApiError } from '../api/client'
import { useDeviceValues } from '../devices/ports'
import { FormError } from '../feedback/FormError'
import { useHost } from '../host/host'
import type { Service } from '../service/service'
import { Button, Modal } from '../ui'
import { FileFields } from './FileFields'
import { FoundBox } from './FoundBox'
import { toDraft, toParams } from './files'
import { JobFields } from './JobFields'
import { jobParams, jobsOf, toJob } from './jobs'

/** Changes a check of a file or a job. */
export function EditOwnDialog({ service, onClose }: { service: Service; onClose: () => void }) {
  const client = useQueryClient()
  const host = useHost(service.host_id).data?.name
  const [name, setName] = useState(service.name)
  const [draft, setDraft] = useState(() => toDraft(service.params))
  const [job, setJob] = useState(() => toJob(service.params))
  const isJob = service.params.part === 'job'
  const jobs = jobsOf(useDeviceValues(service.host_id, isJob).data ?? [])
  const save = useMutation({
    mutationFn: () => api<Service>('PUT', `/services/${service.id}`, { name: name.trim(), params: isJob ? jobParams(job) : toParams(draft) }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  const taken = save.error instanceof ApiError && save.error.status === 409 ? save.error.message : undefined
  const common = { host: host ?? 'the server', name, onName: setName, error: save.error, taken }
  return (
    <Modal
      open
      onClose={onClose}
      title={`Edit ${service.name}`}
      size="lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="own" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="own"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        {isJob ? (
          <JobFields {...common} jobs={jobs} draft={job} onChange={setJob} />
        ) : (
          <>
            <FileFields {...common} draft={draft} onChange={setDraft} />
            <FoundBox host={service.host_id} path={draft.path} />
          </>
        )}
        {!taken && <FormError error={save.error} shown={save.error instanceof ApiError ? Object.keys(save.error.fields) : []} />}
      </form>
    </Modal>
  )
}
