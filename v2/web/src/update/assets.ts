/** The files with a hash in their name that an index.html asks for. */
export const assetsIn = (html: string): string[] => [...html.matchAll(/(?:src|href)="(\/assets\/[^"]+)"/g)].map((m) => m[1] ?? '')

/** Whether `html`, what the server hands out now, is Sentinel's page with
 * other files than the open page was made from. Anything else, such as a
 * proxy's error or sign-in page, says nothing about an update. */
export function isOtherBuild(html: string, mine: readonly string[]): boolean {
  if (!html.includes('<title>Sentinel</title>')) return false
  return assetsIn(html).some((a) => !mine.includes(a))
}
