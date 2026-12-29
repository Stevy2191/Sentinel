// The jokes of the web app. Never in the facts of a problem, reports, tickets,
// TV mode, status pages or the audit log, never a fake problem or a changed
// number; off per person in their preferences (`useFun`). Those in alerts are
// the server's (alerts/jokes.rs), with a switch of their own. Each kind is
// named in help/easter-eggs.md.

export const LOADING_LINES = [
  'Asking the switches nicely…',
  'Counting packets…',
  'Untangling cables…',
  'Checking whether it is DNS…',
  'Waiting for spanning tree to converge…',
  'Turning it off and on again…',
  'Looking for the any key…',
  'Following the blinking lights…',
  'Negotiating full duplex…',
  'Blaming the firewall…',
  'Pinging the pinger…',
  'Finding who unplugged it…',
  'Reading the label on the wrong cable…',
  'Waking up the database…',
  'Refilling the bit bucket…',
  'Asking the intern…',
  'Looking busy…',
  'Warming up the server room…',
  'Reticulating subnets…',
  'Feeding the hamsters…',
  'Checking under the raised floor…',
  'Reading the manual, for once…',
  'Convincing the printer…',
  'Opening the Eye…',
  'Dusting off the console cable…',
  'Rounding up stray packets…',
  'Searching the couch for spare IP addresses…',
  'Trying the other power supply…',
  'Jiggling the connector…',
  'Pretending this was in the documentation…',
] as const

/** A line beside the title of a page, by its path in app/pages.ts. Problems and
 * the audit log never get any. */
export const PAGE_LINES: Record<string, readonly string[]> = {
  // Short: little room is left beside the search and the buttons.
  '/hosts': ['Pets, not cattle.', 'One of these runs payroll.', 'Do not reboot the old one.'],
  '/hosts/agents': ['The name is Agent. Sentinel Agent.', 'Licensed to poll.'],
  '/hosts/retired': ['They had a good uptime.', 'Gone to a nice farm. A server farm.'],
  '/services': ['They also serve who only sit and listen on port 443.', 'Like a restaurant, but everyone complains when it is quiet.'],
  '/outside': ["Somebody else's computer, somebody else's problem.", 'There is no cloud. There is just a longer list of people to call.'],
  '/downtimes': ['The best kind of outage: the scheduled kind.', '"It will only take five minutes."'],
  '/latency': ['The speed of light is not configurable. We checked.', 'It is not slow. It is taking the scenic route.'],
  '/map': ['Here be dragons. And one unlabeled switch.', 'X marks the patch panel.'],
  '/graphs': ['If it goes up and to the right, ask what it measures first.', 'Graphs: because "it feels slow" is not a unit.'],
  '/dashboards': ['Best viewed from across the room, with folded arms.', 'Management loves this page.'],
  '/tools/network': ['It is not DNS. There is no way it is DNS. It was DNS.', 'I would tell you a UDP joke, but you might not get it.', 'A TCP joke: do you want to hear it? Yes, I want to hear it. OK, here it comes…'],
  '/tools/find': ['It is always in the last port you look at.', 'Have you looked behind the couch?'],
  '/tools/addresses': ["There's no place like 127.0.0.1.", 'IPv6: enough addresses for every grain of sand to have its own outage.'],
  '/tools/find/jacks': ['Jack of all walls.', 'The label says 14B. The label lies.'],
  '/config/hosts/new': ['Another one joins the watch.', 'Name it well. You will type this at 3 AM.'],
  '/config/folders': ['A place for everything, and everything in "Misc".', 'Tidy folders, tidy mind, same old cables.'],
  '/config/rules': ['The art of being woken up.', 'Set it to 100% and sleep. (Do not.)'],
  '/config/credentials': ['"public" is not a password. It is a cry for help.', 'If it is on a sticky note, it is multi-factor: you also need the monitor.'],
  '/config/discovery': ['Boldly pinging where no one has pinged before.', 'You will find a device nobody remembers buying.'],
  '/config/profiles': ['Every vendor follows the standard. Their own.', 'Swipe right on your next switch.'],
  '/tools/configs': ['Saved before someone types "reload".', 'Because "I remember what I changed" has never been true.'],
  '/config/tags': ['Tag. You are it.', 'There are two hard things: naming, caches, and off-by-one errors.'],
  '/config/integrations/channels': ['Many ways to ruin a dinner.', 'Carrier pigeon support is still in review. RFC 1149, look it up.'],
  '/alerting/actions': ['If this, then somebody else.', 'For every action there is an equal and opposite ticket.'],
  '/alerting/on-call': ['Sleep is just scheduled downtime for people.', 'May your phone be quiet and your coffee strong.'],
  '/admin/users': ['Layer 8 of the OSI model.', 'Error found between keyboard and chair.'],
  '/admin/settings': ['With great power comes great electricity bills.', 'Do not press the red button. There is no red button. Good.'],
  '/admin/backups': ["Schrödinger's backup: both good and bad until you restore it.", 'Two is one, one is none, and none is a résumé update.'],
  '/admin/system': ['Who watches the watcher? You do. Right here.', 'Physician, heal thyself.'],
  '/maps': ['You are here. The server is over there.', 'Folding it back up is the hard part.'],
  '/sites': ['Every site has one closet nobody has the key to.', 'Location, location, ventilation.'],
  '/config/hosts/several': ['Buy one, get two hundred and fifty-four.'],
  '/config/nagios': ['Welcome home. You may put down the text editor.'],
  '/config/snmp-checks': ['The S stands for simple. Yes, really.', '1.3.6.1.4.1… that is also my luggage combination.'],
  '/config/snmp-checks/tree': ['Do not feed the OIDs.', 'You can not see the forest for the leaf nodes.'],
  '/config/integrations': ['Plays well with others.'],
  '/admin/tokens': ['Good for one ride. Do not lose it on the train.'],
  '/downtimes/calendar': ['Pick a date. Your users will pick the same one for their deadline.'],
  '/about': ['No packets were harmed in the making of this software.', 'Made with Rust. The good kind.'],
  '/profile': ['It is you!', 'Looking good. The camera is off, though.'],
}

/** On the Overview, only when everything is OK. */
export const QUIET_LINES = ["Nothing's broken. Suspicious.", 'So quiet you can hear the fans.', 'All green. Do not touch anything.', 'Quick, look busy.', 'The Eye is bored. That is good news.'] as const

/** After planning a downtime, and on About with nothing to update. */
export const DOWNTIME_LINE = 'Officially not your problem until it ends.'
export const NEWEST_LINE = 'Nothing to update. Go outside.'

/** What the eye in the logo says when it is poked. */
export const POKE_LINES = ['Ow. That was my eye.', 'I see you.', 'Do you poke all your monitoring systems?', 'I was watching that switch.', 'One does not simply poke the Eye.'] as const

/** In place of the keys under the search box, for these words exactly. */
const SEARCH_LINES: Record<string, string> = {
  dns: 'It is always DNS.',
  "it's always dns": 'It was DNS. It is always DNS.',
  'its always dns': 'It was DNS. It is always DNS.',
  coffee: "418: I'm a teapot.",
  tea: "418: I'm a teapot. Finally, someone gets it.",
  42: 'Now, what was the question?',
  'one ring': 'That would be a very small network topology.',
  'sudo make me a sandwich': 'Okay.',
  'make me a sandwich': 'What? Make it yourself.',
  'hello world': 'Hello, you. Everything is being watched.',
  xyzzy: 'Nothing happens.',
  'any key': 'It is the big one between Ctrl and hope.',
  'raise my salary': 'Permission denied. This incident will be reported.',
  'who unplugged it': 'It was the vacuum cleaner. It is always the vacuum cleaner.',
  'open the pod bay doors': "I'm sorry, Dave. I'm afraid I can't do that.",
  'the cake': 'is a lie.',
  'up up down down left right left right b a': 'Almost. Now press them instead, outside this box.',
}

export const searchLine = (query: string): string | undefined => {
  const typed = query.trim().toLowerCase().replaceAll('’', "'").replace(/\s+/g, ' ')
  return Object.hasOwn(SEARCH_LINES, typed) ? SEARCH_LINES[typed] : undefined
}

/** Under the result of a network tool. */
export const homeLine = (target: string): string | undefined => (/^(127\.\d+\.\d+\.\d+|::1|localhost)$/i.test(target.trim()) ? `There's no place like ${target.trim()}.` : undefined)

/** Beside how long a server has been up. */
export function uptimeLine(days: number): string | undefined {
  if (days >= 1000) return 'Old faithful. Maybe patch it?'
  if (days >= 365) return 'Nobody dares to reboot it now.'
  return undefined
}

/** What a page says on a special day, in place of its own lines. */
export function dayLine(day: Date): string | undefined {
  const [month, date, weekday] = [day.getMonth() + 1, day.getDate(), day.getDay()]
  const special: Record<string, string> = {
    '1-1': 'Happy New Year! All counters are back to zero. Except uptime.',
    '2-29': 'Leap day: the date bugs come out to play.',
    '3-14': 'Happy Pi Day. 3.14159 and still no Raspberry Pi in stock.',
    '4-1': 'Today every alert is real. Sorry.',
    '5-4': 'May the Fourth be with your failover.',
    '9-22': 'Happy Hobbit Day. The Eye is watching the Shire VLAN.',
    '10-31': 'The scariest costume today: an expired certificate.',
    '12-24': 'Not a creature was stirring, not even a mouse. (USB device disconnected.)',
    '12-25': 'Merry Christmas! Whatever it is, it can wait. Probably.',
    '12-31': 'Last change window of the year: closed.',
  }
  const found = special[`${month}-${date}`]
  if (found) return found
  // The last Friday of July.
  if (month === 7 && weekday === 5 && date > 24) return 'Happy SysAdmin Day! You deserve cake.'
  if (weekday === 5 && date === 13) return 'Friday the 13th. Maybe do not deploy.'
  if (weekday === 5) return 'It is read-only Friday.'
  return undefined
}

const pick = (lines: readonly string[], random: number) => lines[Math.floor(random * lines.length)]

export function loadingLine(random = Math.random()): string {
  return pick(LOADING_LINES, random) ?? LOADING_LINES[0]
}

export const quietLine = (random = Math.random()) => pick(QUIET_LINES, random)
export const pokeLine = (random = Math.random()) => pick(POKE_LINES, random)

/** The line for a visit to a page: on about every second one, so it stays a
 * surprise. On a special day half of them are about the day. */
export function pageLine(path: string | undefined, day = new Date(), random: () => number = Math.random): string | undefined {
  const own = path !== undefined && Object.hasOwn(PAGE_LINES, path) ? PAGE_LINES[path] : undefined
  if (!own || random() >= 0.5) return undefined
  const today = dayLine(day)
  return today && random() < 0.5 ? today : pick(own, random())
}

const KONAMI = ['ArrowUp', 'ArrowUp', 'ArrowDown', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'ArrowLeft', 'ArrowRight', 'b', 'a']

/** Takes keys one by one and says when the last ones were the code. */
export function konami(): (key: string) => boolean {
  let last: string[] = []
  return (key) => {
    last = [...last, key.length === 1 ? key.toLowerCase() : key].slice(-KONAMI.length)
    if (!KONAMI.every((k, i) => last[i] === k)) return false
    last = []
    return true
  }
}
