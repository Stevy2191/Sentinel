import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { FormError } from '../feedback/FormError'
import { helpPath } from '../help/data'
import { useOwnArticles, type ServiceRunbook } from '../help/own'
import { Button, Card, Modal, Select } from '../ui'
import type { Service } from './service'

/** The Help article that says what to do when this service fails. */
export function RunbookCard({ service }: { service: Service }) {
  const mayEdit = can(useMe(), 'inventory.edit')
  const [editing, setEditing] = useState(false)
  const now = useQuery({ queryKey: ['service', service.id, 'runbook'], queryFn: ({ signal }) => api<ServiceRunbook>('GET', `/services/${service.id}/runbook`, undefined, signal) })
  const r = now.data
  if (!r || (!r.runbook && !mayEdit)) return null
  return (
    <Card
      title="Runbook"
      actions={
        mayEdit && (
          <button type="button" className="text-brand hover:underline" onClick={() => setEditing(true)}>
            Change
          </button>
        )
      }
    >
      {r.runbook ? (
        <p className="text-sm">
          <Link to={helpPath(r.runbook.slug)} className="text-brand hover:underline">
            {r.runbook.title}
          </Link>
          {!r.own && <span className="text-muted"> (the host’s)</span>}
        </p>
      ) : (
        <p className="text-sm text-muted">None</p>
      )}
      {editing && <RunbookDialog service={service} now={r} onClose={() => setEditing(false)} />}
    </Card>
  )
}

function RunbookDialog({ service, now, onClose }: { service: Service; now: ServiceRunbook; onClose: () => void }) {
  const client = useQueryClient()
  const articles = useOwnArticles()
  const [slug, setSlug] = useState(now.own ? (now.runbook?.slug ?? '') : '')
  const save = useMutation({
    mutationFn: () => api('PUT', `/services/${service.id}/runbook`, { runbook: slug || null }),
    onSuccess: async () => {
      await client.invalidateQueries()
      onClose()
    },
  })
  return (
    <Modal
      open
      onClose={onClose}
      title={`Runbook for ${service.name}`}
      size="sm"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate()}>
            Save
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <Select
          label="Article"
          value={slug}
          onChange={(e) => setSlug(e.target.value)}
          options={[{ value: '', label: 'The same as its host' }, ...(articles.data ?? []).map((a) => ({ value: a.slug, label: a.title }))]}
          help={articles.data?.length === 0 ? 'There are none yet. Write one in the Help wiki.' : undefined}
        />
        <FormError error={save.error ?? articles.error} />
      </div>
    </Modal>
  )
}
