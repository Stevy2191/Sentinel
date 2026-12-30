import { useState } from 'react'
import { useSearchParams } from 'react-router'
import type { MenuIcon } from '../app/NavIcon'
import { PageHeader } from '../app/PageHeader'
import { SubMenu } from '../app/SubMenu'
import { Loading } from '../feedback/Loading'
import { signInFor, useOwnCredentials } from '../own-credentials/own'
import { History } from '../tools/History'
import { MakerTool } from '../tools/MakerTool'
import { RunView } from '../tools/RunView'
import { SubnetTool } from '../tools/SubnetTool'
import { ToolForm } from '../tools/ToolForm'
import { useRun, usePlaces, useStart, type From, type Options, type Run, type Tool } from '../tools/tools'

type Item = Tool | 'subnet' | 'maker' | 'history'

const MENU: Array<{ name: string; icon: MenuIcon; items: Array<[Item, string]> }> = [
  { name: 'Reachability', icon: 'reach', items: [['ping', 'Ping'], ['mtr', 'MTR'], ['traceroute', 'Traceroute']] },
  { name: 'Services', icon: 'services', items: [['dns', 'DNS lookup'], ['ports', 'Port check'], ['certificate', 'Certificate']] },
  { name: 'Utilities', icon: 'utilities', items: [['subnet', 'Subnet calculator'], ['maker', 'MAC address maker']] },
  { name: 'Past runs', icon: 'history', items: [['history', 'History']] },
]
const ITEMS = MENU.flatMap(({ items }) => items.map(([key]) => key))

/** Tools that ask from the Sentinel server or a device, and two that ask nobody. */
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
        <SubMenu label="Tools" current={item} groups={MENU.map((g) => ({ ...g, items: g.items.map(([key, name]) => ({ key, name, to: link(key) })) }))} />
        <div className="flex min-w-0 flex-1 flex-col gap-4 lg:min-h-0">
          {item === 'subnet' ? <SubnetTool /> : item === 'maker' ? <MakerTool /> : item === 'history' ? <History /> : <Runner key={item} tool={item} />}
        </div>
      </div>
    </div>
  )
}

/** Where a run was asked from, to ask from there again. */
const placeOf = ({ from }: Run): From | undefined => (from?.host_id ? { host: from.host_id, ...(from.address && { address: from.address }) } : undefined)

/** The form of a tool, and the run below it. */
function Runner({ tool }: { tool: Tool }) {
  const [params, setParams] = useSearchParams()
  const id = Number(params.get('run')) || null
  const shown = useRun(id)
  const start = useStart()
  const [typed, setTyped] = useState(params.get('target'))
  const [signIn, setSignIn] = useState('')
  const own = useOwnCredentials().data ?? []
  const places = usePlaces(tool).data
  // A run that is opened fills in the form; one that is started came from it.
  const run = shown.data?.run
  const [opened] = useState(id)
  if (opened !== null && opened === id && shown.isPending) return <Loading />
  const target = typed ?? run?.target ?? ''
  const go = (what: string, options: Options, from?: From) =>
    start.mutate({ tool, target: what, options, ...(from && { from }) }, { onSuccess: (r) => setParams({ tool, target: what, run: String(r.id) }, { replace: id !== null }) })
  // Which one it was is not kept with the run.
  const again = (r: Run) => {
    const from = placeOf(r)
    const shared = places?.find((p) => p.host.id === from?.host)?.shared ?? true
    const own_credential = from && signInFor(signIn, own, shared, r.mine && r.from?.own)
    go(r.target, r.options, from && { ...from, ...(own_credential && { own_credential }) })
  }
  return (
    <>
      <ToolForm tool={tool} target={target} options={run?.options ?? {}} from={run && placeOf(run)} signIn={signIn} before={(run?.mine && run.from?.own) ?? false} onSignIn={setSignIn} busy={start.isPending} error={start.error} onRun={go} onTarget={setTyped} />
      {id !== null && <RunView key={id} id={id} onAgain={again} />}
    </>
  )
}
