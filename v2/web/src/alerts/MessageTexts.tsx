import { useEffect, useRef, useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { ApiError, api } from '../api/client'
import { fieldError } from '../api/field-error'
import { Field, Popover, Select, Tabs, TextInput } from '../ui'
import { TEXT_TABS, ownText, textFor, textKey, type MessageText, type TextDrafts, type TextTab, type Texts } from './texts'

interface Props {
  texts: Texts
  channel: { id: number; name: string }
  drafts: TextDrafts
  onChange: (drafts: TextDrafts) => void
}

/** What the messages of a channel say, with an example of the result. */
export function MessageTexts({ texts, channel, drafts, onChange }: Props) {
  const [tab, setTab] = useState<TextTab>('problem')
  const [update, setUpdate] = useState('repeat')
  const [every, setEvery] = useState(false)
  const body = useRef<HTMLTextAreaElement>(null)
  const event = tab === 'update' ? update : tab
  const scope = every ? null : channel.id
  const text = textFor(texts, drafts, event, scope)
  const set = (next: MessageText | null) => onChange({ ...drafts, [textKey(event, scope)]: next })
  const preview = usePreview(event, text)
  const insert = (macro: string) => {
    const at = body.current
    const from = at?.selectionStart ?? text.body.length
    const to = at?.selectionEnd ?? from
    set({ ...text, body: text.body.slice(0, from) + macro + text.body.slice(to) })
    // Once the new text is in the box.
    requestAnimationFrame(() => {
      at?.focus()
      at?.setSelectionRange(from + macro.length, from + macro.length)
    })
  }
  return (
    <Tabs label="Messages" items={TEXT_TABS.map(({ key, label }) => ({ key, label }))} value={tab} onChange={setTab}>
      <div className="space-y-4">
        <div className="grid gap-4 sm:grid-cols-2">
          {tab === 'update' && <Select label="When" value={update} onChange={(e) => setUpdate(e.target.value)} options={TEXT_TABS[2].events.map((value) => ({ value, label: texts.standard.find((s) => s.event === value)?.about ?? value }))} />}
          <Select
            label="Text for"
            value={every ? 'every' : 'this'}
            onChange={(e) => setEvery(e.target.value === 'every')}
            options={[
              { value: 'this', label: `Only ${channel.name}` },
              { value: 'every', label: 'Every channel' },
            ]}
          />
        </div>
        <TextInput label="Subject" maxLength={200} className="font-mono" value={text.subject} onChange={(e) => set({ ...text, subject: e.target.value })} error={fieldError(preview.error, 'subject')} />
          <Field label="Message" error={fieldError(preview.error, 'body')}>
            {({ id, describedBy, invalid }) => <textarea ref={body} id={id} rows={9} maxLength={5000} aria-invalid={invalid || undefined} aria-describedby={describedBy} value={text.body} onChange={(e) => set({ ...text, body: e.target.value })} className="w-full rounded-md border border-line bg-bg px-3 py-2 font-mono text-sm" />}
          </Field>
        <div className="flex flex-wrap items-center gap-2">
          <Popover label="+ Macro" title="Macros" align="left">
            {(close) => (
              <ul className="max-h-64 overflow-y-auto text-sm">
                {texts.macros.map((m) => (
                  <li key={m.name}>
                    <button
                      type="button"
                      className="w-full rounded px-2 py-1.5 text-left hover:bg-raised"
                      onClick={() => {
                        close()
                        insert(`{${m.name}}`)
                      }}
                    >
                      <span className="block font-mono">{`{${m.name}}`}</span>
                      <span className="block text-muted">{m.about}</span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </Popover>
          {ownText(texts, drafts, event, scope) && (
            <button type="button" className="text-sm text-brand hover:underline" onClick={() => set(null)}>
              {every ? 'Use Sentinel’s own text' : 'Use the text for every channel'}
            </button>
          )}
        </div>
        {preview.data && (
          <section aria-label="Preview" className="rounded-lg border border-line px-4 py-3 text-sm">
            <h3 className="mb-1 text-muted">Preview</h3>
            <p className="break-words font-semibold">{preview.data.subject}</p>
            <p className="mt-1 whitespace-pre-wrap [overflow-wrap:anywhere]">{preview.data.text}</p>
          </section>
        )}
      </div>
    </Tabs>
  )
}

/** The text with an example problem, a moment after someone stops typing. */
function usePreview(event: string, text: MessageText) {
  const { subject, body } = text
  const [settled, setSettled] = useState({ event, subject, body })
  useEffect(() => {
    const t = setTimeout(() => setSettled({ event, subject, body }), 300)
    return () => clearTimeout(t)
  }, [event, subject, body])
  return useQuery({
    queryKey: ['alert-preview', settled],
    queryFn: ({ signal }) => api<{ subject: string; text: string }>('POST', `/alert-templates/${settled.event}/preview`, { subject: settled.subject, body: settled.body }, signal),
    placeholderData: keepPreviousData,
    retry: (n, e) => !(e instanceof ApiError) && n < 2,
    staleTime: Infinity,
  })
}
