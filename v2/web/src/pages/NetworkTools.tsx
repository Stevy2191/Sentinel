import { useState } from 'react'
import { Link, useSearchParams } from 'react-router'
import { PageHeader } from '../app/PageHeader'
import { Loading } from '../feedback/Loading'
import { cx } from '../ui'
import { History } from '../tools/History'
import { MakerTool } from '../tools/MakerTool'
import { RunView } from '../tools/RunView'
import { SubnetTool } from '../tools/SubnetTool'
import { ToolForm } from '../tools/ToolForm'
import { useRun, useStart, type Options, type Tool } from '../tools/tools'

type Item = Tool | 'subnet' | 'maker' | 'history'

const MENU: Array<[string, Array<[Item, string]>]> = [
  ['Reachability', [['ping', 'Ping'], ['mtr', 'MTR'], ['traceroute', 'Traceroute']]],
  ['Services', [['dns', 'DNS lookup'], ['ports', 'Port check'], ['certificate', 'Certificate']]],
  ['Utilities', [['subnet', 'Subnet calculator'], ['maker', 'MAC address maker']]],
  ['Past runs', [['history', 'History']]],
]
const ITEMS = MENU.flatMap(([, items]) => items.map(([key]) => key))

/** Tools that ask from the Sentinel server, and two that ask nobody. */
export function NetworkTools() {
  const [params] = useSearchParams()
  const asked = params.get('tool')
  const item = ITEMS.find((i) => i === asked) ?? 'ping'
  const target = params.get('target') ?? ''
  const link = (to: Item) => `/tools/network?${new URLSearchParams({ tool: to, ...(target && { target }) })}`
  return (
    <div className="flex min-h-full flex-col gap-4 lg:h-full">
      <PageHeader title="Network tools" />
      <div className="flex min-h-0 flex-1 flex-col gap-4 lg:flex-row">
        <nav aria-label="Tools" className="flex shrink-0 flex-wrap gap-x-4 gap-y-1 self-stretch overflow-y-auto rounded-xl border border-line bg-surface p-3 text-sm lg:w-52 lg:flex-col lg:flex-nowrap">
          {MENU.map(([title, items]) => (
            <div key={title} className="lg:mb-2">
              <h2 className="px-2 py-1 text-xs font-medium text-muted">{title}</h2>
              <ul className="flex flex-wrap lg:block">
                {items.map(([key, name]) => (
                  <li key={key}>
                    <Link to={link(key)} aria-current={key === item ? 'page' : undefined} className={cx('block rounded-md px-2 py-1.5', key === item ? 'bg-nav-active font-medium text-fg' : 'text-muted hover:bg-raised hover:text-fg')}>
                      {name}
                    </Link>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </nav>
        <div className="flex min-w-0 flex-1 flex-col gap-4 lg:min-h-0">
          {item === 'subnet' ? <SubnetTool /> : item === 'maker' ? <MakerTool /> : item === 'history' ? <History /> : <Runner key={item} tool={item} />}
        </div>
      </div>
    </div>
  )
}

/** The form of a tool, and the run below it. */
function Runner({ tool }: { tool: Tool }) {
  const [params, setParams] = useSearchParams()
  const id = Number(params.get('run')) || null
  const shown = useRun(id)
  const start = useStart()
  const [typed, setTyped] = useState(params.get('target'))
  // A run that is opened fills in the form; one that is started came from it.
  const run = shown.data?.run
  const [opened] = useState(id)
  if (opened !== null && opened === id && shown.isPending) return <Loading />
  const target = typed ?? run?.target ?? ''
  const go = (what: string, options: Options) =>
    start.mutate({ tool, target: what, options }, { onSuccess: (r) => setParams({ tool, target: what, run: String(r.id) }, { replace: id !== null }) })
  return (
    <>
      <ToolForm tool={tool} target={target} options={run?.options ?? {}} busy={start.isPending} error={start.error} onRun={go} onTarget={setTyped} />
      {id !== null && <RunView key={id} id={id} onAgain={(r) => go(r.target, r.options)} />}
    </>
  )
}
