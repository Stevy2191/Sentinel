import { ApiError } from './client'

/** The server's reason for one field, if that is what was wrong. */
export function fieldError(error: unknown, field: string): string | undefined {
  return error instanceof ApiError ? error.fields[field] : undefined
}
