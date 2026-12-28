import { useState } from 'react'
import { PageHeader } from '../app/PageHeader'
import { NewToken } from '../tokens/NewToken'
import { TokenList } from '../tokens/TokenList'
import { Button, buttonClass } from '../ui'

/** Everyone's keys for scripts, for administrators. One's own are on the
 * profile page too. */
export function Tokens() {
  const [making, setMaking] = useState(false)
  return (
    <div className="space-y-4">
      <PageHeader
        title="API tokens"
        detail="Keys for scripts: yours and everyone’s."
        actions={
          <>
            <a className={buttonClass()} href="/api/v2/openapi.json" target="_blank" rel="noreferrer">
              API description
            </a>
            <Button variant="primary" onClick={() => setMaking(true)}>
              + New token
            </Button>
          </>
        }
      />
      <TokenList everyone />
      {making && <NewToken onClose={() => setMaking(false)} />}
    </div>
  )
}
