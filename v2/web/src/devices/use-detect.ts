import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { useCredentialChoices } from '../credentials/credentials'
import type { Detected } from './devices'

export type Detecting = ReturnType<typeof useDetect>

interface Looking {
  /** Where to look. Empty: nothing to look at yet. */
  address: string
  /** The folder it is or will be in: it decides which credentials fit. */
  folder: number | undefined
  found: Detected | null
  onFound: (found: Detected | null) => void
  enabled?: boolean
}

/** Asking a device what it is, with one credential or each that fits. */
export function useDetect({ address, folder, found, onFound, enabled = true }: Looking) {
  const choices = useCredentialChoices({ folder }, enabled && folder !== undefined)
  const usable = choices.data?.filter((c) => c.allowed === 'yes')
  const [wanted, setWanted] = useState('')
  const credential = usable?.some((c) => String(c.id) === wanted) ? wanted : ''
  const look = useMutation({
    mutationFn: () => api<Detected>('POST', '/devices/detect', { address, folder_id: folder, credential_ids: credential ? [Number(credential)] : [] }),
    onMutate: () => onFound(null),
    onSuccess: onFound,
  })
  const read = found?.credential
  return {
    usable,
    credential,
    setCredential: (id: string) => {
      setWanted(id)
      look.reset()
      onFound(null)
    },
    look,
    ready: enabled && !!address && folder !== undefined && !!usable?.length,
    /** The credential that worked, when the folder chosen since does not allow it. */
    barred: read && usable && !usable.some((c) => c.id === read.id) ? read.name : null,
  }
}
