import { useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useStepUp } from '../auth/step-up'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Button, buttonClass, Checkbox, Modal, useToast } from '../ui'
import { Changes, Kept } from './Changes'
import { SECTIONS, type ImportPlan, type Section } from './versions'

/** The configuration as it is now, as a file. */
export function ExportDialog({ onClose }: { onClose: () => void }) {
  const [picked, setPicked] = useState<Section[]>(SECTIONS.map((s) => s.key))
  const all = picked.length === SECTIONS.length
  const href = `/api/v2/config-versions/export${all ? '' : `?sections=${picked.join(',')}`}`
  return (
    <Modal
      open
      onClose={onClose}
      title="Export"
      description="A file for another Sentinel. It has no passwords, credentials or alert channels in it."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          {picked.length > 0 ? (
            <a href={href} download="sentinel-config.json" className={buttonClass('primary')} onClick={onClose}>
              Download
            </a>
          ) : (
            <Button variant="primary" disabled>
              Download
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3">
        {SECTIONS.map((s) => (
          <Checkbox
            key={s.key}
            label={s.label}
            checked={picked.includes(s.key)}
            onChange={(e) => {
              const on = e.target.checked
              setPicked((p) => SECTIONS.map((x) => x.key).filter((k) => (k === s.key ? on : p.includes(k))))
            }}
          />
        ))}
      </div>
    </Modal>
  )
}

const MAX_BYTES = 3_900_000

/** Adds what is in a file, after a look at what that does. */
export function ImportDialog({ onClose }: { onClose: () => void }) {
  const guard = useStepUp()
  const toast = useToast()
  const client = useQueryClient()
  const input = useRef<HTMLInputElement>(null)
  const [name, setName] = useState('')
  const look = useMutation({
    mutationFn: async (document: unknown) => ({ document, plan: await api<ImportPlan>('POST', '/config-versions/import/preview', { document }) }),
  })
  const go = useMutation({
    mutationFn: ({ document, plan }: { document: unknown; plan: ImportPlan }) => guard(() => api<ImportPlan>('POST', '/config-versions/import', { document, based_on: plan.based_on })),
    onSuccess: async () => {
      onClose()
      toast.push({ kind: 'success', title: 'The file is imported' })
      await client.invalidateQueries()
    },
    // It says that something changed since: show what it would do now.
    onError: (_, { document }) => look.mutate(document),
  })
  const [wrong, setWrong] = useState<string | null>(null)
  const choose = async (file: File) => {
    look.reset()
    go.reset()
    setName(file.name)
    setWrong(null)
    if (file.size > MAX_BYTES) {
      setWrong('This file is too large. Export it in parts.')
      return
    }
    try {
      look.mutate(JSON.parse(await file.text()))
    } catch {
      setWrong('This is not a configuration file of Sentinel.')
    }
  }
  const p = wrong ? undefined : look.data?.plan
  return (
    <Modal
      open
      onClose={onClose}
      title="Import"
      description="Adds and changes what is in the file. Nothing is removed."
      size="lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!p || p.changes.length === 0} busy={go.isPending} onClick={() => look.data && go.mutate(look.data)}>
            Import
          </Button>
        </>
      }
    >
      <div className="space-y-5 text-sm">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
          <Button onClick={() => input.current?.click()}>{name ? 'Choose another file' : 'Choose a file'}</Button>
          <span className="min-w-0 break-words text-muted">{name}</span>
          <input
            ref={input}
            type="file"
            accept=".json,application/json"
            hidden
            aria-label="File"
            onChange={(e) => {
              const file = e.target.files?.[0]
              // The same file can be chosen again after a change.
              e.target.value = ''
              if (file) void choose(file)
            }}
          />
        </div>
        {wrong && (
          <p role="alert" className="text-crit">
            {wrong}
          </p>
        )}
        {look.isPending && <Loading />}
        {p && (p.changes.length > 0 ? <Changes title="What the import changes" changes={p.changes} /> : <p>Nothing would change.</p>)}
        {p && p.rules.length > 0 && (
          <section aria-label="Hosts the new rules match">
            <h3 className="mb-2 font-semibold">Hosts the new rules match</h3>
            <ul className="space-y-1">
              {p.rules.map((r) => (
                <li key={r.name} className="break-words">
                  {r.name} <span className="text-muted">{r.hosts === 1 ? '1 host' : `${r.hosts} hosts`}</span>
                </li>
              ))}
            </ul>
          </section>
        )}
        {p && <Kept title="What is left out" kept={p.kept} />}
        <FormError error={go.error ?? look.error} />
      </div>
    </Modal>
  )
}
