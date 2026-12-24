import { createServer, type AddressInfo } from 'node:net'

/** A mail server that takes everything and keeps it: one entry for each
 * message handed over, whatever connection it came on. */
export async function mailServer() {
  const messages: { to: string[]; data: string }[] = []
  const server = createServer((socket) => {
    let rest = ''
    let to: string[] = []
    let data: string[] | null = null
    socket.on('error', () => undefined)
    socket.write('220 test ESMTP\r\n')
    socket.on('data', (chunk) => {
      const lines = (rest + chunk.toString()).split('\r\n')
      rest = lines.pop() ?? ''
      for (const line of lines) {
        if (data) {
          if (line !== '.') {
            data.push(line)
            continue
          }
          messages.push({ to, data: data.join('\n') })
          data = null
          to = []
          socket.write('250 queued\r\n')
        } else if (/^DATA/i.test(line)) {
          data = []
          socket.write('354 go ahead\r\n')
        } else if (/^QUIT/i.test(line)) {
          socket.end('221 bye\r\n')
        } else {
          if (/^RCPT/i.test(line)) to.push(line.replace(/^.*<(.*)>.*$/, '$1'))
          socket.write('250 ok\r\n')
        }
      }
    })
  })
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done))
  return { port: (server.address() as AddressInfo).port, messages, close: () => server.close() }
}
