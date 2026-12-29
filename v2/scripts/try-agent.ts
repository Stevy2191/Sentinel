// Installs the agent the way a person does, with /install.sh, on several Linux
// systems, against a new and empty Sentinel on this machine. Each must be
// trusted and show up as a host; then the package is removed again.
//
//   SENTINEL_DEMO_PORT=3101 node scripts/try-agent.ts SETUP-CODE debian alma arch
//
// "here" is this machine itself (needs sudo): only on a machine of CI's. The
// others are containers with their own systemd, which need --privileged.
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { BASE_URL, Client, DEMO_USER, totp } from '../web/e2e/seed.ts'

const SYSTEMS: Record<string, { image: string; prepare?: string }> = {
  debian: { image: 'debian:13', prepare: 'apt-get update && apt-get install -y systemd systemd-sysv dbus curl' },
  ubuntu: { image: 'ubuntu:24.04', prepare: 'apt-get update && apt-get install -y systemd systemd-sysv dbus curl' },
  alma: { image: 'almalinux/9-init' },
  opensuse: {
    image: 'opensuse/leap:15.6',
    // The packages of the release itself are enough. When one of the other
    // sources cannot be read, zypper installs everything and still fails (106).
    prepare: 'zypper -n modifyrepo --disable --all && zypper -n modifyrepo --enable repo-oss && zypper -n install systemd dbus-1 curl gawk',
  },
  // Neither .deb nor .rpm.
  arch: { image: 'archlinux:latest' },
}

/** The agent of Sentinel 1, when TRY_AGENT_V1 is its program: it has the same
 *  names, and has to go on beside the new one. As its own installer left it. */
const OLD = process.env.TRY_AGENT_V1
const OLD_UNIT = `[Unit]
Description=Sentinel monitoring agent

[Service]
Type=simple
EnvironmentFile=/etc/sentinel/agent.conf
ExecStart=/usr/local/bin/sentinel-agent
Restart=always
RestartSec=10

[Install]
WantedBy=multi-user.target
`
const OLD_SETTINGS = 'SENTINEL_URL=http://127.0.0.1:9\nAGENT_ID=agent_trial\nSERVER_TOKEN=srv_trial\nSERVER_NAME=trial\n'

const [code, ...wanted] = process.argv.slice(2)
if (!code || wanted.length === 0) throw new Error('say the setup code and the systems')

const run = (program: string, args: string[], input?: string | Buffer) =>
  execFileSync(program, args, { input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'inherit'], timeout: 300_000 })
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms))

const c = new Client()
await c.call('POST', '/setup/account', { code, ...DEMO_USER })
const { secret } = await c.call<{ secret: string }>('POST', '/auth/authenticator')
await c.call('POST', '/auth/authenticator/confirm', { code: totp(secret) })
let confirmed = Date.now()
/** The second step lasts 5 minutes, and each code works once. */
async function confirm() {
  if (Date.now() - confirmed < 60_000) return
  await c.call('POST', '/auth/mfa/step-up', { code: totp(secret) })
  confirmed = Date.now()
}
await c.call('POST', '/setup/basics', { server_name: 'Trial', time_zone: 'America/Chicago' })
await c.call('POST', '/setup/finish')

/** Images, and the packages in them, come from servers that somebody else runs.
 *  It takes about a minute; when one hangs or fails, the next try may work. */
async function makeImage(image: string, args: string[], input = '') {
  for (let left = 2; ; left--) {
    try {
      // What it says goes to the log, so that one sees where it hangs.
      execFileSync('docker', args, { input, stdio: ['pipe', 'inherit', 'inherit'], timeout: 180_000 })
      return
    } catch (e) {
      if (left === 0) throw e
      console.log(`no ${image}; trying again`)
      await sleep(15_000)
    }
  }
}

/** Only fetched when it is not here: one can be made by hand. */
function isHere(image: string): boolean {
  try {
    execFileSync('docker', ['image', 'inspect', image], { stdio: 'ignore' })
    return true
  } catch {
    return false
  }
}

/** Runs a line there as root. */
type Shell = (line: string, input?: string | Buffer) => string

async function start(system: string): Promise<{ sh: Shell; stop: () => void }> {
  if (system === 'here') return { sh: (line, input) => run('sudo', ['sh', '-c', line], input), stop: () => undefined }
  const it = SYSTEMS[system]
  if (!it) throw new Error(`not known: ${system}`)
  let image = process.env[`TRY_AGENT_${system.toUpperCase()}`] ?? it.image
  if (it.prepare && image === it.image) {
    image = `sentinel-try-${system}`
    await makeImage(image, ['build', '--progress=plain', '-t', image, '-'], `FROM ${it.image}\nRUN ${it.prepare}\n`)
  } else if (!isHere(image)) {
    await makeImage(image, ['pull', image])
  }
  const name = `sentinel-try-${system}-${process.pid}`
  // Its network is this machine's: only there does the agent speak plain http.
  const flags = ['--rm', '--privileged', '--cgroupns=private', '--network=host', '--tmpfs=/run', '--tmpfs=/tmp']
  // Where the machine still has the old control groups, new versions of systemd
  // do not start; the container then gets the new ones itself.
  const groups = '[ -e /sys/fs/cgroup/cgroup.controllers ] || { umount -R /sys/fs/cgroup; mount -t cgroup2 none /sys/fs/cgroup; }'
  const init = ['--entrypoint=', '--name', name, image, 'sh', '-c', `${groups}; exec $(command -v /sbin/init || echo /usr/lib/systemd/systemd)`]
  run('docker', ['run', '-d', ...flags, ...init])
  const sh: Shell = (line, input) => run('docker', ['exec', '-i', name, 'sh', '-c', line], input)
  const stop = () => run('docker', ['rm', '-f', name])
  try {
    // At first nobody answers at all, and that is not started either.
    for (let i = 0; !/running|degraded/.test(sh('systemctl is-system-running || true')); i++) {
      if (i > 60) throw new Error(`${system} does not start`)
      await sleep(500)
    }
  } catch (e) {
    stop()
    throw e
  }
  return { sh, stop }
}

function expect(what: string, is: boolean, text: string) {
  if (!is) throw new Error(`${what}:\n${text}`)
}

const REMOVE =
  'if command -v dpkg > /dev/null && dpkg -s sentinel-agent > /dev/null 2>&1; then dpkg -P sentinel-agent; elif rpm -q sentinel-agent; then rpm -e sentinel-agent; else systemctl disable --now sentinel-agent; fi >&2'

/** Needs a machine with a UUID of its own. */
async function copiedAndInstalledAgain(sh: Shell, get: string, host: number | undefined) {
  type Seen = { id: number; state: string; reason: string; host: { id: number } | null }
  const wait = async (what: string, is: (all: Seen[]) => boolean) => {
    for (let i = 0; ; i++) {
      const all = await c.call<Seen[]>('GET', '/agents')
      if (is(all)) return all
      if (i > 60) throw new Error(`${what}:\n${JSON.stringify(all)}`)
      await sleep(1000)
    }
  }
  // As if this were a clone: its key was made on another machine.
  sh('echo 11111111-2222-4333-8444-555555555555 > /var/lib/sentinel-agent/agent.machine && systemctl restart sentinel-agent')
  const all = await wait('a copy asks', (all) => all.some((a) => a.state === 'waiting' && a.reason === 'copy'))
  expect('the original stays trusted', all.some((a) => a.state === 'trusted' && a.host?.id === host), JSON.stringify(all))
  // Installed again with nothing left: the same host, and nobody is asked. The
  // original said goodbye when it stopped.
  sh(`${REMOVE}; rm -rf /var/lib/sentinel-agent /etc/sentinel-agent`)
  const { token } = await c.call<{ token: string }>('POST', '/agents/tokens', { name: 'Trial again', folder_id: 1, max_uses: 1, hours: 1 })
  const said = sh(`${get} | sh -s -- --token ${token}`)
  expect('installed again', said.includes('This host reports to Sentinel.'), said)
  await wait('it has its host back', (all) => all.some((a) => a.state === 'trusted' && a.host?.id === host) && all.some((a) => a.reason === 'replaced'))
}

/** What scripts/try-releases.sh makes: the releases `base`, `good` and `bad`, signed
 *  with a key of their own. `RELEASE_TO` is the command that has the server hand
 *  one out; it gets the folder as its last word. */
const RELEASE = process.env.TRY_AGENT_RELEASE
const RELEASE_TO = process.env.TRY_AGENT_RELEASE_TO ?? ''
const hand = (release: string) => run('sh', ['-c', `${RELEASE_TO} "$1"`, 'sh', `${RELEASE}/${release}`])

/** The agent updates itself, and with `bad` comes back from one that does not
 *  work, which takes 5 minutes. */
async function updates(sh: Shell, id: number, bad: boolean) {
  type Listed = { id: number; update: string; update_failed: string | null }
  const how = async () => (await c.call<Listed[]>('GET', '/agents')).find((a) => a.id === id)
  const until = async (what: string, is: (a: Listed) => boolean) => {
    for (let i = 0; i < 420; i++) {
      const now = await how()
      if (now && is(now)) return
      await sleep(1000)
    }
    throw new Error(`${what}: ${JSON.stringify(await how())}\n${sh('journalctl -u sentinel-agent-update -u sentinel-agent --no-pager | tail -40')}`)
  }
  sh('cat > /etc/sentinel-agent/release-keys', readFileSync(`${RELEASE}/key.pub`))
  sh('systemctl restart sentinel-agent')
  const before = sh('sha256sum /usr/bin/sentinel-agent')
  hand('good')
  await until('a new release is there', (a) => a.update === 'available')
  await confirm()
  await c.call('POST', '/agents/update', { agents: [id] })
  await until('it is updated', (a) => a.update === 'current')
  const after = sh('sha256sum /usr/bin/sentinel-agent')
  expect('another program', before !== after, after)
  console.log('It updated itself.')
  if (!bad) return
  hand('bad')
  await until('another release is there', (a) => a.update === 'available')
  await confirm()
  await c.call('POST', '/agents/update', { agents: [id] })
  await until('it went back', (a) => a.update === 'failed')
  expect('the program from before', sh('sha256sum /usr/bin/sentinel-agent') === after, '')
  console.log(`It went back from one that does not work: ${(await how())?.update_failed}`)
}

for (const system of wanted) {
  console.log(`== ${system}`)
  if (RELEASE) hand('base')
  const { sh, stop } = await start(system)
  const oldRuns = () => sh('systemctl is-active sentinel-v1-agent || true').trim() === 'active'
  try {
    if (OLD) {
      sh('mkdir -p /etc/sentinel && cat > /usr/local/bin/sentinel-agent && chmod 755 /usr/local/bin/sentinel-agent', readFileSync(OLD))
      sh('cat > /etc/sentinel/agent.conf', OLD_SETTINGS)
      sh('cat > /etc/systemd/system/sentinel-agent.service', OLD_UNIT)
      sh('systemctl daemon-reload && systemctl enable --now sentinel-agent')
    }
    const ask = { name: `Trial ${system}`, folder_id: 1, max_uses: 1, hours: 1 }
    await confirm()
    const { token } = await c.call<{ token: string }>('POST', '/agents/tokens', ask)
    const get = `if command -v curl > /dev/null; then curl -fsS --noproxy '*' ${BASE_URL}/install.sh; else wget -qO- ${BASE_URL}/install.sh; fi`
    const said = sh(`${get} | sh -s -- --token ${token}`)
    console.log(said)
    expect('installed', said.includes('This host reports to Sentinel.'), said)
    if (OLD) expect('the agent of Sentinel 1 goes on beside it', oldRuns(), said)
    const user = sh('ps -o user= -C sentinel-agent 2>/dev/null || stat -c %U /proc/$(systemctl show -p MainPID --value sentinel-agent)')
    // `ps` cuts long names.
    expect('not root', /^sentinel/.test(user.trim()), user)
    sh('test ! -e /var/lib/sentinel-agent/install-token')
    expect('its key is private', sh('stat -c %a /var/lib/sentinel-agent').trim() === '700', '')
    const again = sh(`${get} | sh`)
    expect('updated without a token', again.includes('This host reports to Sentinel.'), again)

    const agents = await c.call<{ state: string; host: { id: number } | null }[]>('GET', '/agents')
    const mine = agents.filter((a) => a.state === 'trusted')
    expect('one agent', mine.length === 1 && mine[0]?.host != null, JSON.stringify(agents))
    // The first report has what needs no second look; the next ones the rest.
    const need = ['cpu_pct', 'memory_pct', 'load_5', 'uptime', 'processes']
    let has: { metric: string; instance: string; value: number | null }[] = []
    for (let i = 0; i < 90 && !need.every((m) => has.some((v) => v.metric === m)); i++) {
      await sleep(1000)
      has = await c.call('GET', `/hosts/${mine[0]?.host?.id}/values`)
    }
    const shown = has.map((v) => `${v.metric}${v.instance && ` ${v.instance}`} ${v.value}`).join('\n')
    expect('its values', need.every((m) => has.some((v) => v.metric === m)), shown)
    console.log(shown)
    // A script that root puts there, under all the limits of the service. The
    // folder came with the package.
    sh('cat > /etc/sentinel-agent/checks/try.sh && chmod 755 /etc/sentinel-agent/checks/try.sh', '#!/bin/sh\necho "0 \\"Who runs it\\" n=1 $(id -un)"\n')
    let says: { metric: string; instance: string; text: string | null }[] = []
    const line = () => says.find((v) => v.metric === 'script_check' && v.instance === 'Who runs it')?.text ?? ''
    for (let i = 0; i < 90 && !line(); i++) {
      await sleep(1000)
      says = await c.call('GET', `/hosts/${mine[0]?.host?.id}/values`)
    }
    expect('its script', line() === 'ok, sentinel-agent', JSON.stringify(says.filter((v) => v.metric.startsWith('script_'))))
    // The disks of a container are those of its host: the service that asks them
    // is there, and leaves them alone.
    const disks = sh('systemctl is-enabled sentinel-agent-disks.timer; systemctl start sentinel-agent-disks.service; systemctl show -p ConditionResult sentinel-agent-disks.service')
    expect('its disks', (system === 'here' ? /^enabled\s/ : /^enabled\s+ConditionResult=no\s*$/).test(disks), disks)
    // Which updates wait, from the lists that the making of the image left or not:
    // it says so either way, and a service of its own does it.
    if (/^(here|debian|ubuntu|alma)$/.test(system)) {
      sh('systemctl start sentinel-agent-packages.service')
      const state = () => says.find((v) => v.metric === 'updates_state')?.text ?? ''
      for (let i = 0; i < 90 && !state(); i++) {
        await sleep(1000)
        says = await c.call('GET', `/hosts/${mine[0]?.host?.id}/values`)
      }
      console.log(says.filter((v) => /^(updates_|restart_)/.test(v.metric)).map((v) => `${v.metric} ${v.text ?? ''}`).join('\n'))
      expect('its updates', /^(looked$|failed, )/.test(state()), JSON.stringify(says))
    }
    // Its checks come with the first whole report, a moment after its values.
    const wants = ['Agent reports', 'CPU', 'Memory', 'Restarted']
    let items: { name: string; state: string; output: string }[] = []
    for (let i = 0; i < 60 && !wants.every((n) => items.some((s) => s.name === n)); i++) {
      if (i > 0) await sleep(1000)
      items = (await c.call<{ items: typeof items }>('GET', `/status/services?host_id=${mine[0]?.host?.id}&limit=100`)).items
    }
    const checks = items.map((s) => `${s.name}: ${s.state} ${s.output}`).join('\n')
    expect('its checks', wants.every((n) => items.some((s) => s.name === n)), checks)
    console.log(checks)
    if (RELEASE) await updates(sh, mine[0]!.id, system === wanted.at(-1))
    // Only root may read which machine this is, and in a container it would be
    // the one below.
    const uuid = sh('cat /run/sentinel-agent/machine-uuid 2>/dev/null || true').trim()
    expect('its UUID', (uuid !== '') === (system === 'here'), uuid)
    if (system === 'here') await copiedAndInstalledAgain(sh, get, mine[0]?.host?.id)
    sh(REMOVE)
    expect('stopped', sh('systemctl is-active sentinel-agent || true').trim() !== 'active', '')
    if (OLD) expect('the agent of Sentinel 1 still runs', oldRuns(), '')
    await c.call('DELETE', `/hosts/${mine[0]?.host?.id}`)
  } finally {
    stop()
  }
}
console.log('The agent can be installed on all of them.')
