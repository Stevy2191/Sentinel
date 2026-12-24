import { useRef, useState, type ClipboardEvent, type DragEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useNavigate, useParams } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { usePageTitle } from '../app/page-title'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { UnsavedGuard } from '../feedback/UnsavedGuard'
import { helpPath } from '../help/data'
import { OWN_KEY } from '../help/own'
import { Button, Field, Tabs, TextInput } from '../ui'

interface Source {
  title: string
  body: string
}

const PICTURES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp']

/** A file as Base64, without the `data:` part. */
function base64(file: File): Promise<string> {
  return new Promise((done, fail) => {
    const reader = new FileReader()
    reader.onload = () => done(String(reader.result).split(',')[1] ?? '')
    reader.onerror = () => fail(new Error('The picture could not be read.'))
    reader.readAsDataURL(file)
  })
}

/** Writes or changes one of your own Help articles. */
export function HelpEditor() {
  const { article: slug } = useParams()
  usePageTitle(slug ? 'Edit article' : 'New article')
  const source = useQuery({
    queryKey: [...OWN_KEY, slug, 'source'],
    queryFn: ({ signal }) => api<Source>('GET', `/help/articles/${slug}`, undefined, signal),
    enabled: slug !== undefined,
    // Not while someone types.
    refetchOnWindowFocus: false,
    gcTime: 0,
  })
  if (!slug) return <Editor key="new" from={{ title: '', body: '' }} />
  if (source.error) return <ErrorState error={source.error} what="this article" onRetry={() => void source.refetch()} />
  if (!source.data) return <Loading />
  return <Editor key={slug} slug={slug} from={source.data} />
}

function Editor({ slug, from }: { slug?: string; from: Source }) {
  const navigate = useNavigate()
  const client = useQueryClient()
  const [title, setTitle] = useState(from.title)
  const [body, setBody] = useState(from.body)
  const [tab, setTab] = useState('write')
  const text = useRef<HTMLTextAreaElement>(null)
  const file = useRef<HTMLInputElement>(null)
  const save = useMutation({
    mutationFn: () => api<{ slug: string }>(slug ? 'PUT' : 'POST', slug ? `/help/articles/${slug}` : '/help/articles', { title, body }),
    onSuccess: (a) => client.invalidateQueries({ queryKey: OWN_KEY }).then(() => navigate(helpPath(a.slug))),
  })
  const add = useMutation({
    mutationFn: async (files: File[]) => {
      for (const f of files) {
        const { url } = await api<{ url: string }>('POST', '/help/images', { data: await base64(f) })
        const at = text.current?.selectionStart
        const image = `![${f.name.replace(/\.\w+$/, '').replace(/[[\]]/g, '')}](${url})`
        setBody((b) => `${b.slice(0, at ?? b.length)}${image}\n${b.slice(at ?? b.length)}`)
      }
    },
  })
  const pictures = (list: FileList) => [...list].filter((f) => PICTURES.includes(f.type))
  const take = (e: ClipboardEvent | DragEvent, list: FileList | undefined) => {
    const found = list ? pictures(list) : []
    if (found.length === 0) return
    e.preventDefault()
    add.mutate(found)
  }

  return (
    <form
      className="flex min-h-full max-w-4xl flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <UnsavedGuard dirty={!save.isSuccess && !save.isPending && (title !== from.title || body !== from.body)} />
      <h1 className="text-2xl font-semibold">{slug ? 'Edit article' : 'New article'}</h1>
      <TextInput label="Title" required maxLength={120} autoFocus={!slug} placeholder="The fiber to the Annex is cut" value={title} onChange={(e) => setTitle(e.target.value)} error={fieldError(save.error, 'title')} />
      <Tabs
        label="Article"
        items={[
          { key: 'write', label: 'Write' },
          { key: 'preview', label: 'Preview' },
        ]}
        value={tab}
        onChange={setTab}
      >
        {tab === 'write' ? (
          <Field label="Text" required error={fieldError(save.error, 'body')} help="Markdown: ## Heading, **bold**, 1. steps, [link](https://example.org). Paste or drop pictures into it.">
            {({ id, describedBy, invalid }) => (
              <textarea
                ref={text}
                id={id}
                aria-describedby={describedBy}
                aria-invalid={invalid || undefined}
                value={body}
                onChange={(e) => setBody(e.target.value)}
                onPaste={(e) => take(e, e.clipboardData.files)}
                onDrop={(e) => take(e, e.dataTransfer.files)}
                className="h-[55vh] w-full rounded-md border border-line bg-bg p-3 font-mono text-sm"
              />
            )}
          </Field>
        ) : (
          <Preview body={body} />
        )}
      </Tabs>
      <FormError error={add.error} />
      <FormError error={save.error} shown={['title', 'body']} />
      <div className="flex flex-wrap gap-2">
        <input
          ref={file}
          type="file"
          accept={PICTURES.join(',')}
          multiple
          hidden
          aria-label="Pictures"
          onChange={(e) => {
            if (e.target.files) add.mutate(pictures(e.target.files))
            e.target.value = ''
          }}
        />
        <Button className="mr-auto" busy={add.isPending} disabled={tab !== 'write'} onClick={() => file.current?.click()}>
          Add a picture
        </Button>
        <Button onClick={() => void navigate(slug ? helpPath(slug) : '/help')}>Cancel</Button>
        <Button type="submit" variant="primary" busy={save.isPending} disabled={add.isPending}>
          Save
        </Button>
      </div>
    </form>
  )
}

function Preview({ body }: { body: string }) {
  const shown = useQuery({
    queryKey: ['help-preview', body],
    queryFn: ({ signal }) => api<{ html: string }>('POST', '/help/preview', { body }, signal),
    gcTime: 0,
  })
  if (shown.error) return <ErrorState error={shown.error} what="the preview" onRetry={() => void shown.refetch()} />
  if (!shown.data) return <Loading />
  // Made safe by the server.
  return <div className="help-text min-h-[55vh] rounded-xl border border-line bg-surface p-5" dangerouslySetInnerHTML={{ __html: shown.data.html }} />
}
