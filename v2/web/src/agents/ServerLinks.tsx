import { factsOf, useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { useTriggers } from '../host/triggers'
import { Chip } from '../ui/Chip'

interface ServerLinksProps {
  host: number
  /** So many values are new or gone, for someone to decide about. */
  changes: number
  onTab: (tab: string) => void
  onSnmp?: () => void
  /** It is read over SNMP too. */
  snmp: boolean
}

const LINK = 'text-brand hover:underline'

/** From the services of a server to its triggers and everything it reports,
 * which have no tab of their own there. */
export function ServerLinks({ host, changes, onTab, onSnmp, snmp }: ServerLinksProps) {
  const triggers = useTriggers(host).data?.length
  const [values, offers] = [useDeviceValues(host).data, useOffers(host).data?.offers]
  const facts = values && offers && factsOf(values, offers).filter((f) => f.offer?.status !== 'gone').length
  const number = (n: number | undefined) => (n ? ` (${n.toLocaleString('en-US')})` : '')
  return (
    <>
      <button type="button" className={LINK} onClick={() => onTab('triggers')}>
        Triggers{number(triggers)}
      </button>
      <button type="button" className={LINK} onClick={() => onTab('data')}>
        Everything it reports{number(facts)}
      </button>
      {changes > 0 && <Chip kind="brand">{changes === 1 ? '1 change' : `${changes} changes`}</Chip>}
      {onSnmp && (
        <button type="button" className={LINK} onClick={onSnmp}>
          {snmp ? 'Watch more over SNMP' : 'Read over SNMP'}
        </button>
      )}
    </>
  )
}
