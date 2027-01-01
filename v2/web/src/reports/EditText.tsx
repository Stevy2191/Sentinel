import { useEffect, useRef, useState } from 'react'
import { cx } from '../ui'

interface EditTextProps {
  label: string
  value: string
  onSave: (text: string) => void
  /** More than one line. */
  long?: boolean
  /** On one line, as wide as it is. */
  tight?: boolean
  max?: number
  placeholder?: string
  className?: string
}

/** Words on the sheet that can be typed over. They are saved a moment after
 * the last key and when they are left; what changes elsewhere shows here. */
export function EditText({ label, value, onSave, long, tight, max = 1000, placeholder, className }: EditTextProps) {
  const [text, setText] = useState(value)
  const [sent, setSent] = useState(value)
  const [seen, setSeen] = useState(value)
  if (value !== seen) {
    setSeen(value)
    // Not over what is being typed.
    if (text === sent) {
      setText(value)
      setSent(value)
    }
  }
  const now = useRef({ text, sent, onSave })
  useEffect(() => {
    now.current = { text, sent, onSave }
  })
  const save = () => {
    const { text, sent, onSave } = now.current
    if (text === sent) return
    now.current.sent = text
    setSent(text)
    onSave(text)
  }
  const later = useRef(save)
  useEffect(() => {
    later.current = save
  })
  useEffect(() => {
    const t = setTimeout(() => later.current(), 800)
    return () => clearTimeout(t)
  }, [text])
  useEffect(
    () => () => {
      const { text, sent, onSave } = now.current
      if (text !== sent) onSave(text)
    },
    [],
  )
  const room = cx('rounded border border-dashed', long ? 'min-h-16 px-3 py-2' : 'px-1 py-0.5', tight ? 'whitespace-pre' : 'whitespace-pre-wrap [overflow-wrap:anywhere]')
  return (
    <div className={cx('grid', className)}>
      {/* As high and as wide as what is typed. */}
      <div aria-hidden className={cx('invisible col-start-1 row-start-1', tight ? 'min-w-max' : 'min-w-8', room)}>
        {text || placeholder}{' '}
      </div>
      <textarea
        aria-label={label}
        rows={1}
        cols={1}
        value={text}
        maxLength={max}
        placeholder={placeholder}
        onChange={(e) => setText(long ? e.target.value : e.target.value.replace(/\n/g, ' '))}
        onKeyDown={(e) => {
          if (!long && e.key === 'Enter') e.currentTarget.blur()
        }}
        onBlur={save}
        className={cx(
          'col-start-1 row-start-1 min-w-0 resize-none overflow-hidden bg-transparent text-inherit [font:inherit] [text-align:inherit] placeholder:text-paper-quiet focus:border-solid focus:border-paper-accent',
          room,
          long ? 'border-paper-quiet/50' : 'border-transparent hover:border-paper-quiet/50',
        )}
      />
    </div>
  )
}
