import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { FormError } from '../feedback/FormError'
import { Button, TextInput } from '../ui'
import { keepsTyped, searchAddress, useSearchService, type Found } from './address'

interface AddressFieldProps {
  value: string
  onChange: (address: string) => void
  /** A place was chosen. */
  onPosition: (latitude: number, longitude: number) => void
  error?: string
}

/** The address of a site, with a search that also finds its position. */
export function AddressField({ value, onChange, onPosition, error }: AddressFieldProps) {
  const service = useSearchService()
  const [chosen, setChosen] = useState<string | null>(null)
  const search = useMutation({ mutationFn: searchAddress })
  const typed = value.trim()
  // An answer to what was typed before says nothing about what is there now.
  const current = search.variables === typed && chosen === null
  const places = current ? search.data : undefined
  const pick = (place: Found) => {
    const keep = keepsTyped(typed, place)
    if (!keep) onChange(place.address)
    onPosition(place.latitude, place.longitude)
    setChosen(keep ? 'The street was found, but not the number: check the position. Your address was kept.' : 'Latitude and longitude are filled in.')
  }
  const start = () => {
    setChosen(null)
    search.mutate(typed)
  }
  return (
    <div className="space-y-2">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <TextInput
            label="Address"
            value={value}
            onChange={(e) => {
              setChosen(null)
              onChange(e.target.value)
            }}
            help={service === null ? undefined : `Search fills in the position. It sends this address to ${service === 'own' ? 'your search server' : 'OpenStreetMap'}.`}
            error={error}
          />
        </div>
        {service !== null && (
          <Button className="mt-[1.625rem]" aria-label="Search for this address" busy={search.isPending} disabled={typed.length < 3} onClick={start}>
            Search
          </Button>
        )}
      </div>
      {places && places.length > 0 && (
        <div className="rounded-md border border-line bg-bg">
          <ul aria-label="Places found" className="max-h-56 divide-y divide-line overflow-y-auto">
            {places.map((p) => (
              <li key={`${p.latitude},${p.longitude},${p.label}`}>
                <button type="button" onClick={() => pick(p)} className="w-full px-3 py-2 text-left text-sm hover:bg-raised">
                  {p.label}
                </button>
              </li>
            ))}
          </ul>
          {service === 'openstreetmap' && (
            <p className="border-t border-line px-3 py-1.5 text-xs text-muted">
              <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer" className="hover:underline">
                © OpenStreetMap contributors
              </a>
            </p>
          )}
        </div>
      )}
      <p role="status" className="text-sm text-muted empty:hidden">
        {chosen ?? (places?.length === 0 ? 'Nothing was found. Add the city and state, or fill in the position yourself.' : '')}
      </p>
      {current && <FormError error={search.error} />}
    </div>
  )
}
