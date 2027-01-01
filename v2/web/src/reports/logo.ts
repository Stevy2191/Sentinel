import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { can, useMe } from '../auth/session'
import { useToast } from '../ui'

/** The most a logo may weigh; the server says the same. */
const MOST = 500_000

const read = (file: File) =>
  new Promise<string>((done, fail) => {
    const r = new FileReader()
    r.onload = () => done(String(r.result).replace(/^data:[^,]*,/, ''))
    r.onerror = () => fail(new Error('The file could not be read.'))
    r.readAsDataURL(file)
  })

/** The organization's logo: where it is, and a way to change it for those who may. */
export function useLogo(): { logo: string | null; setLogo?: (file: File | null) => void } {
  const client = useQueryClient()
  const toast = useToast()
  const may = can(useMe(), 'settings.manage')
  const has = useQuery({ queryKey: ['reports', 'logo'], queryFn: ({ signal }) => api<{ version: string | null }>('GET', '/reports/logo/version', undefined, signal) })
  const save = useMutation({
    mutationFn: async (file: File | null) => {
      if (!file) return api('DELETE', '/reports/logo')
      if (file.size > MOST) throw new Error('A logo can be 500 KB at most.')
      return api('PUT', '/reports/logo', { data: await read(file) })
    },
    onSuccess: () => client.invalidateQueries({ queryKey: ['reports', 'logo'] }),
    onError: (e) => toast.push({ kind: 'error', title: 'The logo was not changed', detail: e.message }),
  })
  const version = has.data?.version
  return { logo: version ? `/api/v2/reports/logo?v=${version}` : null, setLogo: may ? (f) => save.mutate(f) : undefined }
}
