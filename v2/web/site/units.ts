// "What it watches" on the home page: device fronts, drawn as text while the
// site is built.
import type { HelpArticle } from '../src/help/types'

const GOLD = '#ffc861'
const ORANGE = '#f58a2e'
const RED = '#ff5a3c'
const DEEP = '#0a262d'
const CREAM = '#ffedc9'
const DULL = '#46707b'
const repeat = (n: number, draw: (i: number) => string) => Array.from({ length: n }, (_, i) => draw(i)).join('')

/** `art` is drawn in 340 x 60. */
const UNITS: Array<{ title: string; text: string; article: string; art: string }> = [
  {
    title: 'Switches, routers, firewalls and Wi-Fi',
    text: 'Every port, its traffic and its neighbors, temperature, VPN tunnels, and a nightly copy of the configuration that shows what changed.',
    article: 'front-panels',
    art:
      repeat(24,i=>{const x=4+(i%12)*24+(i%12>5?10:0),y=i<12?4:32;return `<rect x="${x}" y="${y}" width="20" height="24" rx="2" fill="${DEEP}"/><rect x="${x+5}" y="${y+(i<12?18:2)}" width="10" height="4" fill="${[3,8,17,21].includes(i)?DULL:i===14?ORANGE:GOLD}"/>`})+`<rect x="308" y="4" width="28" height="24" rx="2" fill="${DULL}"/><rect x="308" y="32" width="28" height="24" rx="2" fill="${DULL}"/>`,
  },
  {
    title: 'Linux and Windows servers',
    text: 'One command installs a small agent. It reports CPU, memory, disks, network and system services, and can watch your own files, logs and scripts.',
    article: 'install-the-agent',
    art:
      repeat(8,i=>`<rect x="${4+i*32}" y="4" width="27" height="52" rx="3" fill="${DEEP}"/><rect x="${10+i*32}" y="12" width="15" height="4" fill="${DULL}"/><rect x="${10+i*32}" y="19" width="15" height="4" fill="${DULL}"/><circle cx="${17.5+i*32}" cy="47" r="3.500" fill="${i===5?ORANGE:GOLD}"/>`)+`<path d="M268 44h12l7-26 10 34 8-20 5 12h26" fill="none" stroke="${GOLD}" stroke-width="3" stroke-linejoin="round"/>`,
  },
  {
    title: 'Docker containers',
    text: 'Which ones run, how healthy they are and how much they use. For Linux servers, when you turn it on.',
    article: 'docker',
    art:
      repeat(9,i=>{const r=i<5?0:1,x=(r?38:4)+(r?i-5:i)*67;return `<rect x="${x}" y="${r?4:32}" width="62" height="24" fill="${[GOLD, ORANGE, CREAM, DULL, GOLD, DULL, GOLD, ORANGE, CREAM][i]}"/>`+repeat(5,j=>`<rect x="${x+8+j*10}" y="${(r?4:32)+5}" width="3" height="14" fill="${DEEP}" opacity=".45"/>`)}),
  },
  {
    title: 'UPSes and printers',
    text: 'Whether the UPS runs on battery, and for how many minutes more. What stops the printer, and how much toner is left.',
    article: 'ups',
    art:
      `<rect x="4" y="6" width="170" height="48" rx="6" fill="none" stroke="${CREAM}" stroke-width="4"/><rect x="178" y="20" width="8" height="20" fill="${CREAM}"/>`+repeat(6,i=>`<rect x="${14+i*26}" y="15" width="20" height="30" fill="${i<4?GOLD:'#1f4c54'}"/>`)+`<path d="M216 4 200 32H212L206 56 230 24H217L224 4Z" fill="${ORANGE}"/>`+repeat(4,i=>`<rect x="${250+i*23}" y="6" width="15" height="48" fill="${DEEP}"/><rect x="${250+i*23}" y="${[14,26,18,42][i]}" width="15" height="${[40,28,36,12][i]}" fill="${[CREAM, GOLD, ORANGE, RED][i]}"/>`),
  },
  {
    title: 'Websites, DNS and certificates',
    text: 'Whether the page loads and says what it should. A warning before a certificate or a domain name runs out.',
    article: 'website-checks',
    art:
      `<rect x="4" y="4" width="332" height="52" rx="8" fill="${DEEP}"/><path d="M26 27V21A8 8 0 0 1 42 21V27" fill="none" stroke="${GOLD}" stroke-width="4"/><rect x="21" y="26" width="26" height="20" rx="3" fill="${GOLD}"/><text x="62" y="38" fill="${CREAM}" font-size="21" font-weight="600">example.org</text><text x="322" y="38" text-anchor="end" fill="${ORANGE}" font-size="21" font-weight="700">14 days left</text>`,
  },
  {
    title: 'Backups and scheduled jobs',
    text: 'The job tells Sentinel it ran. When it stays silent, Sentinel tells you.',
    article: 'push-checks',
    art:
      repeat(7,i=>{const x=26+i*48,b=i===5;return `<circle cx="${x}" cy="30" r="20" fill="${b?'none':GOLD}" stroke="${b?RED:GOLD}" stroke-width="4" ${b?'stroke-dasharray="6 6"':''}/>`+(b?`<text x="${x}" y="38" text-anchor="middle" fill="${CREAM}" font-size="22" font-weight="800">?</text>`:`<path d="M${x-8} 31l6 6 11-13" fill="none" stroke="${DEEP}" stroke-width="4"/>`)}),
  },
  {
    title: 'Services somebody else runs',
    text: 'When Zoom or GitHub fails, it answers the first question everybody asks: is it them or us?',
    article: 'outside-services',
    art:
      `<rect x="4" y="4" width="160" height="52" rx="26" fill="#ff5a3c"/><circle cx="32" cy="30" r="14" fill="${DEEP}"/><path d="M27 25 37 35M37 25 27 35" stroke="${CREAM}" stroke-width="4"/><text x="58" y="38" fill="${DEEP}" font-size="23" font-weight="800">Them</text><rect x="176" y="4" width="160" height="52" rx="26" fill="${DEEP}"/><circle cx="204" cy="30" r="14" fill="${GOLD}"/><path d="M197 30l5 5 9-10" fill="none" stroke="${DEEP}" stroke-width="4"/><text x="230" y="38" fill="${CREAM}" font-size="23" font-weight="800">Us</text>`,
  },
]

export function units(articles: HelpArticle[], base: string): string {
  return UNITS.map(({ title, text, article, art }) => {
    if (!articles.some((a) => a.slug === article)) throw new Error(`site/units.ts links to "${article}", but help/${article}.md does not exist`)
    return `<a class="unit" href="${base}wiki/${article}/"><h3>${title}</h3><p>${text}</p><svg viewBox="0 0 340 60" preserveAspectRatio="xMinYMid meet" aria-hidden="true">${art}</svg></a>`
  }).join('')
}
