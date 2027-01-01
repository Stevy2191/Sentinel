// A Proxmox cluster that is made up, with the same answers as the tests of the
// server (crates/sentinel-virt/made-up), for the browser tests. By hand:
//   node web/e2e/proxmox-server.ts 8006
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { createServer, type Server } from 'node:https'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const MADE_UP = join(import.meta.dirname, '../../crates/sentinel-virt/made-up')
const said = (name: string) => (JSON.parse(readFileSync(join(MADE_UP, `${name}.json`), 'utf8')) as { data: unknown }).data

/** What the token is that it takes. */
export const TOKEN = { id: 'sentinel@pve!monitoring', secret: 'not-a-real-secret' }

/** Starts it on 127.0.0.1, with a certificate that nobody vouches for. */
export async function proxmox(port = 0): Promise<{ url: string; stop: () => void; server: Server }> {
  const dir = mkdtempSync(join(tmpdir(), 'proxmox-'))
  execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '30', '-subj', '/CN=pve-01.example.org', '-keyout', join(dir, 'key.pem'), '-out', join(dir, 'cert.pem')], { stdio: 'ignore' })
  const tls = { key: readFileSync(join(dir, 'key.pem')), cert: readFileSync(join(dir, 'cert.pem')) }
  rmSync(dir, { recursive: true })
  const now = Math.floor(Date.now() / 1000)
  const answers: Record<string, unknown> = {
    version: said('version'),
    'access/permissions': said('permissions'),
    'cluster/resources': said('resources'),
    'cluster/status': said('status'),
    'cluster/ha/status/current': said('ha'),
    'cluster/backup-info/not-backed-up': said('not-backed-up'),
    'nodes/pve-01/version': said('version'),
    'nodes/pve-02/version': said('version'),
    'nodes/pve-01/disks/zfs': said('zfs'),
    'nodes/pve-02/disks/zfs': said('zfs'),
    'nodes/pve-01/tasks': [{ upid: 'UPID:1', type: 'vzdump', starttime: now - 7300, endtime: now - 7200, user: 'root@pam' }],
    'nodes/pve-02/tasks': [],
    'nodes/pve-01/tasks/UPID:1/log': said('log'),
    'nodes/pve-01/qemu/101/config': said('config-101'),
    'nodes/pve-01/qemu/102/config': said('config-102'),
    'nodes/pve-02/qemu/103/config': said('config-103'),
    'nodes/pve-02/qemu/104/config': said('config-104'),
    'nodes/pve-02/lxc/201/config': said('config-201'),
    'nodes/pve-02/lxc/201/interfaces': said('interfaces-201'),
    'nodes/pve-01/qemu/101/agent/network-get-interfaces': said('agent-101'),
    'nodes/pve-01/qemu/102/agent/network-get-interfaces': said('agent-102'),
  }
  const server = createServer(tls, (req, res) => {
    const path = decodeURIComponent(new URL(req.url ?? '/', 'https://x').pathname).replace('/api2/json/', '')
    const known = req.headers.authorization === `PVEAPIToken=${TOKEN.id}=${TOKEN.secret}`
    const data = answers[path]
    res.writeHead(!known ? 401 : data === undefined ? 501 : 200, { 'content-type': 'application/json' }).end(known && data !== undefined ? JSON.stringify({ data }) : '')
  })
  await new Promise<void>((done) => server.listen(port, '127.0.0.1', done))
  return {
    url: `https://127.0.0.1:${(server.address() as AddressInfo).port}`,
    stop: () => {
      server.closeAllConnections()
      server.close()
    },
    server,
  }
}

if (import.meta.main) console.log((await proxmox(Number(process.argv[2] ?? 8006))).url)
