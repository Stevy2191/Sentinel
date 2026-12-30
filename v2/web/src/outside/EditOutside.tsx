import { useState } from 'react'
import { Link } from 'react-router'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { useService } from '../service/service'
import { Button, Checkbox, Modal, TextInput } from '../ui'
import { FeedChoices } from './FeedChoices'
import { countsOf, useFeed, useForgetOutside, useSaveOutside, withCounts, type Counts, type OutsideService } from './outside'

/** What is written about a service, and what counts of what its vendor says; its
 * other checks are changed on its host. */
export function EditOutside({ service, onClose }: { service: OutsideService; onClose: () => void }) {
  const [draft, setDraft] = useState({ affects: service.affects, page: service.page, follow_route: service.follow_route })
  // Until something is changed, the choices are those of the check.
  const [counts, setCounts] = useState<Counts | null>(null)
  const vendor = useService(service.theirs?.service_id ?? 0, service.theirs !== null)
  const check = vendor.data
  const feed = useFeed(typeof check?.params.url === 'string' ? check.params.url : '')
  const save = useSaveOutside()
  const forget = useForgetOutside()
  return (
    <Modal
      open
      onClose={onClose}
      size={service.theirs ? 'lg' : undefined}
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
          save.mutate({ host: service.host.id, ...draft, check: check && counts ? { id: check.id, name: check.name, params: withCounts(check.params, counts) } : undefined }, { onSuccess: onClose })
        }}
      >
        {service.theirs && (vendor.isPending || feed.isLoading) && <p className="text-sm text-muted">Reading their status page…</p>}
        {(vendor.error ?? feed.error) && (
          <p role="alert" className="text-sm text-warn">
            ▲ {fieldError(feed.error, 'link') ?? (vendor.error ?? feed.error)?.message} The parts you use stay as they are.
          </p>
        )}
        {check && feed.data && <FeedChoices found={feed.data} value={counts ?? countsOf(check.params, feed.data)} onChange={setCounts} everyEdition={!check.params.edition} />}
        <TextInput label="What needs it here" maxLength={200} value={draft.affects} onChange={(e) => setDraft({ ...draft, affects: e.target.value })} error={fieldError(save.error, 'affects')} />
        <TextInput label="Status page for people" value={draft.page} onChange={(e) => setDraft({ ...draft, page: e.target.value })} error={fieldError(save.error, 'page')} />
        <Checkbox label="Follow the route to it" help="Every 10 minutes, step by step." checked={draft.follow_route} onChange={(e) => setDraft({ ...draft, follow_route: e.target.checked })} />
        <p className="text-sm">
          <Link to={`/hosts/${service.host.id}?tab=services`} className="text-brand hover:underline">
            Change its checks
          </Link>
        </p>
        <FormError error={save.error ?? forget.error} shown={['affects', 'page']} />
      </form>
    </Modal>
  )
}
