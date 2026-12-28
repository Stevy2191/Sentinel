import { useState } from 'react'
import { NewToken } from '../tokens/NewToken'
import { TokenList } from '../tokens/TokenList'
import { Button } from '../ui'

/** Your own keys for scripts. Only for people whose roles let them change
 * something: the server refuses the others. */
export function ProfileTokens() {
  const [making, setMaking] = useState(false)
  return (
    <section aria-labelledby="tokens" className="space-y-3">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <h2 id="tokens" className="text-lg font-semibold">
          API tokens
        </h2>
        <p className="text-sm text-muted">Keys that let your scripts use Sentinel as you.</p>
        <Button className="ml-auto" onClick={() => setMaking(true)}>
          + New token
        </Button>
      </div>
      <TokenList />
      {making && <NewToken onClose={() => setMaking(false)} />}
    </section>
  )
}
