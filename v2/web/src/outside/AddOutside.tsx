import { useId, useState } from 'react'
import { ApiError } from '../api/client'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { folderPath, useFolders } from '../inventory/queries'
import { StateBadge } from '../status/StateBadge'
import { Button, Checkbox, Field, Modal, Select, TextInput } from '../ui'
import { useToast } from '../ui/toast-context'
import { badgeState, plain, useAddOutside, useKnown, useLook, type Edition, type FoundFeed, type Known } from './outside'

const OTHER = 'other'

/** A service from the list, or any other with a status page or an address. */
export function AddOutside({ onClose }: { onClose: () => void }) {
  const known = useKnown()
  const folders = useFolders()
  const look = useLook()
  const add = useAddOutside()
  const toast = useToast()
  const id = useId()
  const [choice, setChoice] = useState('')
  const [draft, setDraft] = useState({ name: '', link: '', checks: '', affects: '', folder: '1' })
  const [parts, setParts] = useState<string[]>([])
  const [words, setWords] = useState('')
  const [edition, setEdition] = useState<Edition>('commercial')
  const [regions, setRegions] = useState<string[]>([])
  const set = (change: Partial<typeof draft>) => setDraft((d) => ({ ...d, ...change }))
  const from = known.data?.find((k) => k.name === choice)
  const found = look.data
  const choose = (name: string) => {
    const k = known.data?.find((x) => x.name === name)
    setChoice(name)
    setParts([])
    setWords('')
    setEdition('commercial')
    setRegions([])
    look.reset()
    add.reset()
    set({ name: k?.name ?? '', link: '', checks: (k?.checks ?? []).join('\n') })
    if (k?.feed) look.mutate(k.feed)
  }
  const feed = found?.url ?? from?.feed
  const editions = found?.parts.some((p) => p.edition) ?? false
  const only = found?.parts.length ? parts : words.split(',').map((w) => w.trim()).filter(Boolean)
  const save = () =>
    add.mutate(
      {
        name: draft.name.trim(),
        folder_id: Number(draft.folder),
        checks: draft.checks.split('\n').map((c) => c.trim()).filter(Boolean),
        feed: feed ? { url: feed, parts: only, edition: editions ? edition : null, regions } : null,
        affects: draft.affects,
        page: from?.page ?? (found ? pageOf(draft.link) : ''),
      },
      {
        onSuccess: (made) => {
          toast.push({ kind: 'success', title: `${made.name} added`, detail: 'Its first results come within a few minutes.' })
          onClose()
        },
      },
    )
  const wrong = add.error
  const taken = wrong instanceof ApiError && wrong.status === 409 ? wrong.message : undefined
  const shown = wrong instanceof ApiError ? Object.keys(wrong.fields) : []
  const feedError = shown.filter((f) => f.startsWith('services.')).map((f) => fieldError(wrong, f))[0]
  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title="Add an outside service"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={id} busy={add.isPending} disabled={!choice || look.isPending}>
            Add service
          </Button>
        </>
      }
    >
      <form
        id={id}
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault()
          save()
        }}
      >
        <Select
          label="Service"
          value={choice}
          onChange={(e) => choose(e.target.value)}
          options={[{ value: '', label: 'Choose…' }, ...(known.data ?? []).map((k) => ({ value: k.name, label: k.name })), { value: OTHER, label: 'Another service…' }]}
        />
        {choice && (
          <>
            {choice === OTHER && (
              <div className="flex items-end gap-2">
                <div className="min-w-0 flex-1">
                  <TextInput
                    label="Its status page"
                    placeholder="https://status.example.org"
                    value={draft.link}
                    onChange={(e) => {
                      set({ link: e.target.value })
                      look.reset()
                    }}
                    onKeyDown={(e) => {
                      if (e.key !== 'Enter') return
                      e.preventDefault()
                      if (draft.link.trim()) look.mutate(draft.link)
                    }}
                  />
                </div>
                <Button busy={look.isPending} disabled={!draft.link.trim()} onClick={() => look.mutate(draft.link)}>
                  Read it
                </Button>
              </div>
            )}
            <Says from={from} look={look} found={found} />
            {editions && (
              <Select
                label="Edition"
                value={edition}
                onChange={(e) => {
                  setEdition(e.target.value as Edition)
                  setParts([])
                }}
                options={[{ value: 'commercial', label: 'Commercial' }, { value: 'government', label: 'Government (FedRAMP)' }]}
              />
            )}
            {found && found.parts.length > 1 && <Parts key={edition} all={found.parts.filter((p) => !editions || !p.edition || p.edition === edition)} picked={parts} onChange={setParts} />}
            {found && found.regions.length > 0 && (
              <fieldset className="space-y-2">
                <legend className="text-sm font-medium">Regions you use{regions.length === 0 ? ' (all count)' : ` (${regions.length})`}</legend>
                <div className="grid gap-1.5 sm:grid-cols-2">
                  {found.regions.map((r) => (
                    <Checkbox key={r} label={r} checked={regions.includes(r)} onChange={(e) => setRegions(e.target.checked ? [...regions, r] : regions.filter((x) => x !== r))} />
                  ))}
                </div>
              </fieldset>
            )}
            {found?.parts.length === 0 && (
              <TextInput label="Only notices with these words" placeholder="All notices" value={words} onChange={(e) => setWords(e.target.value)} help="Such as a region or a product, with commas between them." />
            )}
            <TextInput label="Name" required maxLength={128} value={draft.name} onChange={(e) => set({ name: e.target.value })} error={fieldError(wrong, 'name') ?? taken} />
            <Field label="What Sentinel checks itself" help="One on each line: a web page to load, or an address or DNS name to ping." error={fieldError(wrong, 'checks') ?? fieldError(wrong, 'dns_name')}>
              {({ id: box, describedBy, invalid }) => (
                <textarea
                  id={box}
                  rows={3}
                  spellCheck={false}
                  value={draft.checks}
                  placeholder={'https://www.example.org/\n198.51.100.1'}
                  onChange={(e) => set({ checks: e.target.value })}
                  aria-invalid={invalid || undefined}
                  aria-describedby={describedBy}
                  className="w-full rounded-md border border-line bg-bg px-3 py-2 font-mono text-[13px] placeholder:text-muted/70"
                />
              )}
            </Field>
            <div className="grid gap-4 sm:grid-cols-2">
              <TextInput label="What needs it here" maxLength={200} placeholder="Phones" value={draft.affects} onChange={(e) => set({ affects: e.target.value })} error={fieldError(wrong, 'affects')} />
              <Select label="Folder" value={draft.folder} onChange={(e) => set({ folder: e.target.value })} options={(folders.data ?? []).map((f) => ({ value: String(f.id), label: folderPath(f) }))} />
            </div>
          </>
        )}
        <FormError error={feedError ? new Error(feedError) : wrong} shown={feedError || taken ? [] : shown} />
      </form>
    </Modal>
  )
}

/** The page itself, without what follows the host in a feed's address. */
function pageOf(link: string): string {
  const text = link.trim()
  return text.includes('://') ? text : `https://${text}`
}

function Says({ from, look, found }: { from?: Known; look: ReturnType<typeof useLook>; found?: FoundFeed }) {
  return (
    <>
      {from?.note && <p className="text-sm text-muted">{from.note}</p>}
      {look.isPending && <p className="text-sm text-muted">Reading their status page…</p>}
      {look.isError && (
        <p role="alert" className="text-sm text-warn">
          ▲ {fieldError(look.error, 'link') ?? look.error.message}
          {from && ' You can still add it: Sentinel keeps trying.'}
        </p>
      )}
      {found && (
        <p className="flex flex-wrap items-center gap-2 text-sm">
          <StateBadge of="service" state={badgeState(found.state)} />
          <span className="min-w-0 break-words">{plain(found.says)}</span>
        </p>
      )}
    </>
  )
}

/** The parts that count. */
function Parts({ all, picked, onChange }: { all: FoundFeed['parts']; picked: string[]; onChange: (p: string[]) => void }) {
  const [text, setText] = useState('')
  const search = text.trim().toLowerCase()
  // Whole products first; what is in them only when someone looks for it.
  const products = all.some((p) => p.product)
  const shown = all.filter((p) => picked.includes(p.name) || (search ? p.name.toLowerCase().includes(search) : !products || p.product))
  const names = [...new Set(shown.map((p) => p.name))]
  return (
    <fieldset className="space-y-2">
      <legend className="text-sm font-medium">Parts you use{picked.length === 0 ? ' (all count)' : ` (${picked.length})`}</legend>
      {(all.length > 8 || products) && <input type="search" aria-label="Find a part" placeholder="Find a part" value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()} className="h-9 w-full rounded-md border border-line bg-bg px-3 text-sm" />}
      <div className="max-h-40 space-y-1.5 overflow-y-auto rounded-md border border-line px-3 py-2">
        {names.length === 0 && <p className="text-sm text-muted">Nothing found.</p>}
        {names.map((n) => (
          <Checkbox key={n} label={n} checked={picked.includes(n)} onChange={(e) => onChange(e.target.checked ? [...picked, n] : picked.filter((x) => x !== n))} />
        ))}
      </div>
      {products && <p className="text-xs text-muted">Each one counts with all that is in it. Search to choose only a part of one.</p>}
    </fieldset>
  )
}
