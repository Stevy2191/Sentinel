import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { Service } from '../service/service'
import { buttonClass } from '../ui'
import type { Host } from './host'
import { siteUrl } from './host-kinds'

/** Opens the page that a website host is about. */
export function OpenSite({ host, small }: { host: Host; small?: boolean }) {
  const services = useQuery({ queryKey: ['host', host.id, 'services'], queryFn: ({ signal }) => api<Service[]>('GET', `/hosts/${host.id}/services`, undefined, signal), meta: LIVE })
  const url = services.data && siteUrl(host, services.data)
  if (!url) return null
  return (
    <a href={url} target="_blank" rel="noopener noreferrer" className={buttonClass('secondary', small ? 'sm' : undefined)}>
      Open website <span aria-hidden>↗</span>
    </a>
  )
}
