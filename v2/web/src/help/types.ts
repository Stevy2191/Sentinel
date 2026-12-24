export interface HelpSection {
  /** Heading id; empty for the text above the first heading. */
  id: string
  title: string
  level: number
  /** Plain text, for search. */
  text: string
}

export interface HelpArticle {
  slug: string
  title: string
  group: string
  type: 'how-to' | 'reference'
  /** First paragraph, plain text. */
  summary: string
  minutes: number
  /** Everything below the title. */
  html: string
  sections: HelpSection[]
  /** Slugs of the articles it links to. */
  links: string[]
  /** One of your own, not of those that come with Sentinel. */
  own?: { updated_at: string; updated_by: string }
}
