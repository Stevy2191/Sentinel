// The look of every report. The facts come from data.json; nothing in it is
// ever read as markup.
#let data = json("data.json")
#let look = data.look
#let accent = rgb(look.color)
#let ink = rgb("#16191d")
#let quiet = rgb("#5c656e")
#let hair = rgb("#d9dee2")
#let pale = rgb("#f3f5f6")
#let good = rgb("#18794e")
#let warn = rgb("#9a5b00")
#let bad = rgb("#b42318")
#let has-logo = data.logo != ""

#set document(title: data.title, author: look.organization)
#set text(font: "Geist", size: 9.5pt, fill: ink, lang: "en")
#set par(leading: 0.62em, justify: false)
#set page(
  paper: if look.paper == "a4" { "a4" } else { "us-letter" },
  margin: (x: 0.8in, top: 0.85in, bottom: 0.85in),
  header: context if counter(page).get().first() > 1 {
    set text(size: 8pt, fill: quiet)
    grid(columns: (1fr, auto), data.title, data.subtitle)
    v(-4pt)
    line(length: 100%, stroke: 0.5pt + hair)
  },
  footer: {
    set text(size: 8pt, fill: quiet)
    line(length: 100%, stroke: 0.5pt + hair)
    v(-4pt)
    grid(columns: (1fr, auto), look.footer, context [Page #counter(page).display() of #counter(page).final().first()])
  },
)

#let tone(t) = if t == "good" { good } else if t == "warn" { warn } else if t == "bad" { bad } else if t == "quiet" { quiet } else { ink }

#let words(s) = {
  let items = ()
  for l in s.split("\n") {
    if l.starts-with("- ") { items.push(l.slice(2)) } else {
      if items.len() > 0 { list(..items.map(i => text(i)), marker: text(fill: accent, "•"), spacing: 0.75em); items = () }
      if l.trim() != "" { block(spacing: 0.9em, text(l)) }
    }
  }
  if items.len() > 0 { list(..items.map(i => text(i)), marker: text(fill: accent, "•"), spacing: 0.75em) }
}

#let figures(items) = {
  let per = calc.min(items.len(), if items.len() == 5 { 5 } else { 4 })
  grid(
    columns: (1fr,) * calc.max(per, 1),
    gutter: 8pt,
    ..items.map(f => grid.cell(fill: pale, inset: (x: 10pt, y: 10pt), {
      set par(leading: 0.45em)
      text(size: 8pt, fill: quiet, f.label)
      v(-3pt)
      text(size: 17pt, weight: "semibold", f.value)
      if f.note != "" { v(-5pt); text(size: 8pt, fill: quiet, f.note) }
    })),
  )
}

#let cells(t) = {
  set text(size: 8.8pt)
  table(
    columns: t.columns.map(c => if c.share == 0 { auto } else { c.share * 1fr }),
    align: t.columns.map(c => if c.right { right + top } else { left + top }),
    stroke: (_, y) => (bottom: if y == 0 { 0.8pt + ink } else { 0.5pt + hair }),
    inset: (x, _) => (left: if x == 0 { 0pt } else { 6pt }, right: if x == t.columns.len() - 1 { 0pt } else { 6pt }, y: 5.5pt),
    table.header(..t.columns.map(c => text(size: 8pt, weight: "medium", fill: quiet, c.title))),
    ..t.rows.flatten().map(c => {
      let kind = c.at("tone", default: "")
      text(fill: tone(kind), weight: if kind in ("strong", "bad") { "medium" } else { "regular" }, c.text)
      if c.at("note", default: "") != "" { linebreak(); text(size: 8pt, fill: quiet, c.note) }
    }),
  )
}

#let bars(items) = {
  let most = calc.max(..items.map(i => i.value), 0.0001)
  set text(size: 8.8pt)
  grid(
    columns: (auto, 1fr, auto), column-gutter: 10pt, row-gutter: 7pt, align: horizon,
    ..items.map(i => (
      text(i.label),
      block(width: 100%, height: 9pt, radius: 1.5pt, fill: pale, if i.value > 0 { block(width: calc.max(1.2, i.value / most * 100) * 1%, height: 100%, radius: 1.5pt, fill: accent) }),
      align(right, text(weight: "medium", i.shown)),
    )).flatten(),
  )
}

#let columns-over-time(items) = {
  let most = calc.max(..items.map(i => i.value), 0.0001)
  set text(size: 8pt)
  // The last one is the period itself.
  grid(
    columns: (1fr,) * items.len(), column-gutter: 8pt, row-gutter: 5pt, align: center + bottom,
    ..items.enumerate().map(((n, i)) => {
      text(weight: "medium", i.shown)
      v(-6pt)
      block(width: 60%, height: calc.max(1, i.value / most * 70) * 1pt, radius: (top: 1.5pt), fill: if n == items.len() - 1 { accent } else { accent.lighten(55%) })
    }),
    ..items.map(i => text(fill: quiet, i.label)),
  )
}

// Up is a low pale bar and trouble a tall dark one, so it reads in black and white too.
#let days(b) = {
  let day(c) = {
    let (h, f) = if c == "u" { (4pt, accent.lighten(60%)) } else if c == "s" { (8pt, rgb("#d98a1f")) } else if c == "d" { (13pt, bad) } else { (1pt, hair) }
    align(bottom, block(width: 100%, height: 13pt, align(bottom, rect(width: 100%, height: h, fill: f, radius: 0.8pt))))
  }
  set text(size: 8.8pt)
  grid(
    columns: (auto, 1fr, auto), column-gutter: 12pt, row-gutter: 6pt, align: horizon,
    ..b.items.map(i => (
      text(i.label),
      grid(columns: (1fr,) * i.days.len(), column-gutter: 1.5pt, ..i.days.clusters().map(day)),
      align(right, text(weight: "medium", fill: if i.missed { bad } else { ink }, i.shown)),
    )).flatten(),
    [], grid(columns: (1fr, auto), text(size: 8pt, fill: quiet, b.from), text(size: 8pt, fill: quiet, b.to)), [],
  )
}

#let line-chart(b) = layout(size => {
  let (w, h) = (size.width - 44pt, 90pt)
  let up(v) = h - calc.clamp((v - b.low) / (b.top - b.low), 0, 1) * h
  let at(p) = (44pt + p.at(0) * w, up(p.at(1)))
  set text(size: 8pt, fill: quiet)
  block(width: 100%, height: h + 16pt, {
    place(dx: 44pt + b.trouble.at(0) * w, rect(width: calc.max(0.004, b.trouble.at(1) - b.trouble.at(0)) * w, height: h, fill: bad.lighten(86%)))
    for y in (0pt, h / 2, h) { place(dy: y, dx: 44pt, line(length: w, stroke: 0.5pt + hair)) }
    place(dy: -3pt, box(width: 38pt, align(right, b.top_text)))
    place(dy: h - 6pt, box(width: 38pt, align(right, b.low_text)))
    for l in b.limits { place(dx: 44pt, dy: up(l.at), line(length: w, stroke: (paint: bad, thickness: 0.8pt, dash: "dashed"))) }
    let run = ()
    for p in b.points + ((1, none),) {
      if p.at(1) == none {
        if run.len() > 1 { place(curve(stroke: (paint: accent, thickness: 1.2pt, join: "round"), curve.move(run.first()), ..run.slice(1).map(q => curve.line(q)))) }
        run = ()
      } else { run.push(at(p)) }
    }
    for (n, l) in b.limits.enumerate() {
      // Above its line, or below it at the top of the chart.
      let y = up(l.at)
      // A second one stands at the other end: two can be close together.
      let words = box(fill: white, outset: (x: 1pt, y: 0.5pt), text(size: 7.5pt, fill: bad, "Limit " + l.text))
      place(dx: if n == 0 { 46pt } else { 42pt + w - measure(words).width }, dy: if y < 12pt { y + 3pt } else { y - 9pt }, words)
    }
    // Each on one line: as wide as its words are.
    for t in b.ticks {
      let words = box(text(size: 8pt, t.at(1)))
      place(dx: 44pt + t.at(0) * (w - measure(words).width), dy: h + 6pt, words)
    }
  })
  text(size: 8pt, fill: quiet, b.label)
})

#let show-block(b) = {
  if b.type == "words" { words(b.text) }
  else if b.type == "figures" { figures(b.items) }
  else if b.type == "table" { cells(b) }
  else if b.type == "bars" { bars(b.items) }
  else if b.type == "columns" { columns-over-time(b.items) }
  else if b.type == "days" { days(b) }
  else if b.type == "line" { line-chart(b) }
  else if b.type == "nothing" { text(fill: quiet, b.text) }
}

#let only = data.at("only", default: none)
#if only != none {
  // One chart by itself, for Word.
  let logo = only.type == "logo"
  let wide = if look.paper == "a4" { 6.67in } else { 6.9in }
  set page(width: if logo { auto } else { wide }, height: auto, margin: if logo { 0pt } else { (x: 2pt, y: 6pt) }, header: none, footer: none)
  if logo { image(data.logo, height: 26pt) } else { show-block(only) }
} else {
  if has-logo or look.organization != "" {
    let name = text(size: 10.5pt, weight: "medium", look.organization)
    if has-logo { grid(columns: 2, column-gutter: 9pt, align: horizon, image(data.logo, height: 26pt), name) } else { name }
    v(10pt)
  }
  block(width: 100%, height: 2.5pt, fill: accent)
  v(8pt)
  text(size: 23pt, weight: "semibold", data.title)
  v(-10pt)
  text(size: 11pt, fill: quiet, data.subtitle)
  if data.about.len() > 0 {
    v(-1pt)
    set text(size: 8.5pt)
    data.about.map(f => [#text(fill: quiet, f.label) #h(2pt) #text(f.value)]).join(h(16pt))
  }
  v(6pt)
  for s in data.sections {
    if s.new_page { pagebreak(weak: true) }
    v(19pt, weak: true)
    if s.title != "" { heading(level: 1, outlined: false, text(size: 12.5pt, weight: "semibold", s.title)); v(3pt) }
    for b in s.blocks { block(width: 100%, breakable: b.type in ("table", "words"), show-block(b)) }
    v(19pt, weak: true)
  }
}
