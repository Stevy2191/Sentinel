/** For `setParams`: one thing of the address changes, and what a list is
 * filtered by stays. */
export const withParam = (key: string, value: string | null) => (params: URLSearchParams) => {
  const next = new URLSearchParams(params)
  if (value === null) next.delete(key)
  else next.set(key, value)
  return next
}
