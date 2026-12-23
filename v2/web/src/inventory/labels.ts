export interface Label {
  key: string
  value: string
}

/** "rack:A1, owner:network team" as labels, or what is wrong with it. */
export function parseLabels(text: string): { labels: Label[]; error?: string } {
  const labels: Label[] = []
  for (const part of text.split(',').map((p) => p.trim())) {
    if (!part) continue
    const at = part.indexOf(':')
    const [key, value] = at < 0 ? ['', ''] : [part.slice(0, at).trim(), part.slice(at + 1).trim()]
    if (!key || !value) return { labels: [], error: `“${part}” is not a label. Write key:value, such as rack:A1.` }
    labels.push({ key, value })
  }
  return { labels }
}
