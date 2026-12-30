import { useState } from 'react'
import { Link } from 'react-router'
import { useSavedGraphs } from '../../graphs/graphs'
import { Button, cx, Modal } from '../../ui'
import type { Figures } from '../figures'
import { GRAPH_SIZE, needs, TOPICS, type PageBox } from './boxes'
import { Contents } from './Contents'
import { useBoxes } from './data'

type Choice = Pick<PageBox, 'show' | 'style' | 'w' | 'h' | 'graph'> & { key: string; name: string }

interface AddBoxProps {
  site: string
  figures: Figures | undefined
  onAdd: (box: Omit<Choice, 'key' | 'name'>) => void
  onClose: () => void
}

/** Pick what a box shows, then how it looks; each is drawn with the numbers
 * of now. */
export function AddBox({ site, figures, onAdd, onClose }: AddBoxProps) {
  const [topic, setTopic] = useState('hosts')
  const [picked, setPicked] = useState('')
  const graphs = useSavedGraphs().data
  const of = TOPICS.find((t) => t.key === topic)
  const data = useBoxes(needs((of?.styles ?? []).map((s) => ({ show: topic, style: s.key }))), site).data
  const choices: Choice[] =
    topic === 'graph'
      ? (graphs ?? []).map((g) => ({ key: String(g.id), name: g.name, show: topic, style: 'saved', graph: g.id, w: GRAPH_SIZE[0], h: GRAPH_SIZE[1] }))
      : (of?.styles ?? []).map((s) => ({ key: s.key, name: s.name, show: topic, style: s.key, w: s.size[0], h: s.size[1] }))
  const choice = choices.find((c) => c.key === picked) ?? choices[0]
  const add = (c: Choice | undefined) => {
    if (!c) return
    const { show, style, w, h, graph } = c
    onAdd({ show, style, w, h, graph })
  }
  return (
    <Modal
      open
      onClose={onClose}
      size="xl"
      title="Add a box"
      description="Choose what to show, then how it should look. You can change the look at any time."
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!choice} onClick={() => add(choice)}>
            Add box
          </Button>
        </>
      }
    >
      <div className="flex h-[60vh] gap-6">
        <ul aria-label="What to show" className="w-44 shrink-0 space-y-1 text-sm">
          {TOPICS.map((t) => (
            <li key={t.key}>
              <button
                type="button"
                aria-pressed={t.key === topic}
                onClick={() => {
                  setTopic(t.key)
                  setPicked('')
                }}
                className={cx('flex w-full justify-between rounded-md px-3 py-2 text-left', t.key === topic ? 'bg-raised font-medium' : 'text-muted hover:bg-raised hover:text-fg')}
              >
                {t.name} <span className="font-normal text-muted">{t.key === 'graph' ? graphs?.length : t.styles.length}</span>
              </button>
            </li>
          ))}
        </ul>
        <div className="min-w-0 flex-1 overflow-y-auto p-1">
          {topic === 'graph' && graphs?.length === 0 && (
            <p className="text-sm text-muted">
              There are no saved graphs yet. Make one on{' '}
              <Link to="/dashboards" className="text-brand hover:underline">
                Graphs
              </Link>{' '}
              first.
            </p>
          )}
          <fieldset key={topic} className="grid grid-cols-3 gap-3">
            <legend className="sr-only">How it looks</legend>
            {choices.map((c) => (
              <label key={c.key} onDoubleClick={() => add(c)} className={cx('relative min-w-0 cursor-pointer overflow-hidden rounded-lg bg-bg has-[:focus-visible]:outline has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-brand', c.key === choice?.key ? 'ring-2 ring-brand' : 'ring-1 ring-line hover:ring-muted')}>
                <input type="radio" name="look" value={c.key} checked={c.key === choice?.key} onChange={() => setPicked(c.key)} className="sr-only" />
                <span aria-hidden {...{ inert: '' }} className="block h-36 overflow-hidden px-3 pt-3">
                  <span className="block h-[16.5rem] w-[200%] origin-top-left scale-50 overflow-hidden">
                    <Contents box={{ ...c, text: 'Who to call, what to look at first, links: anything you want to have at hand.' }} site={site} figures={figures} data={data} />
                  </span>
                </span>
                <span className="flex items-center justify-between gap-2 border-t border-line/60 px-3 py-2 text-sm font-medium">
                  <span className="truncate">{c.name}</span>
                  {c.key === choice?.key && (
                    <span aria-hidden className="text-brand">
                      ✓
                    </span>
                  )}
                </span>
              </label>
            ))}
          </fieldset>
        </div>
      </div>
    </Modal>
  )
}
