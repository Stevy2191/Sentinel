/** A report on paper, as the server makes it (`sentinel-report`). Times in it
 * are already written out. */
export interface Paper {
  title: string
  subtitle: string
  about: Array<{ label: string; value: string }>
  look: Look
  sections: PaperSection[]
}

export interface Look {
  organization: string
  color: string
  paper: 'letter' | 'a4'
  footer: string
  logo: boolean
}

export interface PaperSection {
  id: string
  kind: string
  title: string
  new_page: boolean
  blocks: Block[]
}

export type Tone = 'strong' | 'quiet' | 'good' | 'warn' | 'bad'
export interface Bar {
  label: string
  value: number
  shown: string
}

export type Block =
  | { type: 'words'; text: string }
  | { type: 'figures'; items: Array<{ label: string; value: string; note?: string }> }
  | { type: 'table'; columns: Array<{ title: string; share?: number; right?: boolean }>; rows: Array<Array<{ text: string; note?: string; tone?: Tone }>> }
  | { type: 'bars'; items: Bar[] }
  | { type: 'columns'; items: Bar[] }
  | { type: 'days'; from: string; to: string; items: Array<{ label: string; shown: string; missed?: boolean; days: string }> }
  | { type: 'line'; label: string; points: Array<[number, number | null]>; top: number; top_text: string; low?: number; low_text?: string; limits?: Array<{ at: number; text: string }>; trouble: [number, number]; ticks: Array<[number, string]> }
  | { type: 'nothing'; text: string }

export type Kind = 'incident' | 'period'
export type Every = 'day' | 'week' | 'month' | 'quarter' | 'year'

/** One part of a report, as it is set up. */
export interface Part {
  id: string
  kind: string
  title: string
  on: boolean
  new_page?: boolean
  /** Of how many. */
  most?: number
  /** Which come first. */
  order?: 'time' | 'longest' | 'severity'
  show?: 'bars' | 'columns' | 'table'
  /** Availability to reach, in percent. */
  target?: number | null
  /** Words that are the same in every report. */
  text?: string
  /** Of availability: what gets a row. */
  per?: 'site' | 'device'
  /** Rows to leave out, by their keys. */
  without?: string[]
  /** Of a timeline: entries that people added, in the report's time zone. */
  notes?: Array<{ at: string; text: string }>
  /** Rows that people added: a text for each column. */
  added?: string[][]
  /** Of a chart: the value it shows. */
  value?: number
}

export interface Covers {
  folders: number[]
  groups: number[]
  /** Group and choice. */
  tags: Array<[number, number]>
  severity: string
  /** Only what took something down, not warnings and high values. */
  only_down: boolean
  outside: boolean
  downtime: boolean
  /** Shorter ones are left out. */
  minutes: number
}

export type Period = { last: Every } | { days: number } | { from: string; to: string }

export interface Schedule {
  on: boolean
  every: Exclude<Every, 'year'>
  weekday: string
  day: number
  time: string
  zone: string
}

export interface Setup {
  name: string
  kind: Kind
  title: string
  period: Period
  compare: boolean
  covers: Covers
  parts: Part[]
  look: Look
  schedule: Schedule
  users: number[]
  emails: string[]
  formats: Array<'pdf' | 'docx'>
  /** A person finishes it before it goes out. */
  review: boolean
}
