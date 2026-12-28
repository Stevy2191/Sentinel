import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { Confirm } from '../feedback/Confirm'
import { Button, Modal, STICKY_HEAD } from '../ui'
import { contents, type MibFile, type MibProblem } from './mibs'

function Problems({ id }: { id: number }) {
  const found = useQuery({ queryKey: ['mibs', 'problems', id], queryFn: ({ signal }) => api<MibProblem[]>('GET', `/mibs/${id}/problems`, undefined, signal) })
  if (!found.data) return <p className="text-muted">{found.error?.message ?? 'Reading…'}</p>
  if (found.data.length === 0) return <p className="text-muted">All of it could be read.</p>
  return (
    <ul className="max-h-40 space-y-1 overflow-y-auto text-muted">
      {found.data.map((p, i) => (
        <li key={i} className="[overflow-wrap:anywhere]">
          {p.line !== null && `Line ${p.line}: `}
          {p.text}
        </li>
      ))}
    </ul>
  )
}

/** The MIB files that people added. */
export function MibFilesDialog({ files, onClose }: { files: MibFile[]; onClose: () => void }) {
  const client = useQueryClient()
  const [open, setOpen] = useState<number>()
  const [going, setGoing] = useState<MibFile>()
  const remove = useMutation({
    mutationFn: (id: number) => api('DELETE', `/mibs/${id}`),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ['mibs'] })
      setGoing(undefined)
    },
  })
  return (
    <>
      <Modal open onClose={onClose} size="lg" title="Your MIB files" footer={<Button onClick={onClose}>Close</Button>}>
        <div className="max-h-[60vh] overflow-y-auto">
          <table className="w-full text-sm" aria-label="Your MIB files">
            <thead className={STICKY_HEAD}>
              <tr>
                <th className="py-2 pr-4 font-medium">File</th>
                <th className="py-2 pr-4 font-medium">What is in it</th>
                <th className="py-2" />
              </tr>
            </thead>
            <tbody>
              {files.map((f) => (
                <tr key={f.id} className="border-b border-line/60 align-top last:border-0">
                  <td className="py-2.5 pr-4 [overflow-wrap:anywhere]">
                    {f.file}
                    <span className="block text-muted">{f.added_by}</span>
                  </td>
                  <td className="space-y-1 py-2.5 pr-4 [overflow-wrap:anywhere]">
                    {f.modules.map((m) => (
                      <p key={m.name}>
                        <strong className="font-medium">{m.name}</strong> <span className="text-muted">{contents(m)}</span>
                        {m.missing.length > 0 && <span className="block text-warn">Needs {m.missing.join(', ')}</span>}
                      </p>
                    ))}
                    {open === f.id && <Problems id={f.id} />}
                  </td>
                  <td className="whitespace-nowrap py-2.5 text-right">
                    <button type="button" aria-expanded={open === f.id} className="mr-4 text-brand hover:underline" onClick={() => setOpen(open === f.id ? undefined : f.id)}>
                      Problems
                    </button>
                    <button type="button" aria-label={`Delete ${f.file}`} className="text-crit hover:underline" onClick={() => setGoing(f)}>
                      Delete
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {files.length === 0 && <p className="py-6 text-center text-sm text-muted">None.</p>}
        </div>
      </Modal>
      {going && (
        <Confirm title={`Delete ${going.file}?`} action="Delete file" busy={remove.isPending} error={remove.error} onConfirm={() => remove.mutate(going.id)} onClose={() => setGoing(undefined)}>
          Checks made with it go on.
        </Confirm>
      )}
    </>
  )
}
