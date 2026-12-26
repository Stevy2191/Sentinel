import { useState } from 'react'
import { Link } from 'react-router'
import { ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, Checkbox, Modal, TextInput } from '../ui'
import { useForgetOutside, useSaveOutside, type OutsideService } from './outside'

/** What is written about a service; its checks are changed on its host. */
export function EditOutside({ service, onClose }: { service: OutsideService; onClose: () => void }) {
  const [draft, setDraft] = useState({ affects: service.affects, page: service.page, follow_route: service.follow_route })
  const save = useSaveOutside()
  const forget = useForgetOutside()
  return (
    <Modal
      open
      onClose={onClose}
      title={service.host.name}
      footer={
        <>
          <Button className="mr-auto" title="Its host and checks stay" busy={forget.isPending} onClick={() => forget.mutate(service.host.id, { onSuccess: onClose })}>
            Take off this page
          </Button>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form="outside" busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form
        id="outside"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate({ host: service.host.id, ...draft }, { onSuccess: onClose })
        }}
      >
        <TextInput label="What needs it here" maxLength={200} value={draft.affects} onChange={(e) => setDraft({ ...draft, affects: e.target.value })} error={fieldError(save.error, 'affects')} />
        <TextInput label="Status page for people" value={draft.page} onChange={(e) => setDraft({ ...draft, page: e.target.value })} error={fieldError(save.error, 'page')} />
        <Checkbox label="Follow the route to it" help="Every 10 minutes, step by step." checked={draft.follow_route} onChange={(e) => setDraft({ ...draft, follow_route: e.target.checked })} />
        <p className="text-sm">
          <Link to={`/hosts/${service.host.id}?tab=services`} className="text-brand hover:underline">
            Change its checks
          </Link>
        </p>
        <FormError error={save.error ?? forget.error} shown={save.error instanceof ApiError ? Object.keys(save.error.fields) : []} />
      </form>
    </Modal>
  )
}
