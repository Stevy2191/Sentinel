import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

/** A place that fits an address (`POST /maps/address-search`). */
export interface Found {
  /** The place in full. */
  label: string
  address: string
  /** The house number was found, not only the street or the town. */
  exact: boolean
  latitude: number
  longitude: number
}

/** Who gets the address of a search; null when search is off. */
export type SearchService = 'openstreetmap' | 'own' | null

export const useSearchService = () =>
  useQuery({ queryKey: ['maps', 'address-search'], queryFn: ({ signal }) => api<{ service: SearchService }>('GET', '/maps/address-search', undefined, signal) }).data?.service ?? null

export const searchAddress = (address: string) => api<Found[]>('POST', '/maps/address-search', { address })

/** A house number that the search does not know is not lost: what was typed stays. */
export const keepsTyped = (typed: string, found: Found) => !found.exact && /\d/.test(typed)
