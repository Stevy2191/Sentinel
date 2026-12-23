import { createContext, useContext } from 'react'

/** Runs a request; if the server wants to be sure it is you first, asks for
 * your second step and runs it again. */
export type StepUp = <T>(request: () => Promise<T>) => Promise<T>

export const StepUpContext = createContext<StepUp | null>(null)

export function useStepUp(): StepUp {
  const guard = useContext(StepUpContext)
  if (!guard) throw new Error('useStepUp must be used inside <StepUpProvider>')
  return guard
}
