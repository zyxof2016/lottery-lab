import type { Form, Game } from './types'

export type EntryField = {
  label: string; min: number; max: number; fixedMin: number; fixedMax: number
  repeatFixed: boolean; totalMin: number; totalMax: number
}
export type EntrySchema = { label: string; kind: string; unitCost: number; fields: EntryField[] }
export type Entries = Record<string, string>
export type EntryIssue = { id: string; message: string }

export type Numbers = { fixed: number[]; pool: number[] }

export const codeId = 'calculator-code'
export const multiplierId = 'calculator-multiplier'
const inputId = (part: string, label: string) => 'calculator-' + part + '-' + label
const fixedId = (field: EntryField) => inputId('fixed', field.label)
const poolId = (field: EntryField) => inputId(field.fixedMax ? 'drag' : 'pool', field.label)
const partsOf = (text: string) => text.normalize('NFKC').trim().split(/[\s,、;+]+/u).filter(Boolean)
const quantity = (min: number, max: number) => min === max ? min + ' 个' : min + '–' + max + ' 个'

export class EntryError extends Error {
  constructor(readonly id: string, message: string) {
    super(message)
  }
}

function readNumbers(text: string, field: EntryField, id: string) {
  const parts = partsOf(text)
  const maxLength = field.max === 9 ? 10 : 2
  if (parts.some(part => !/^\d+$/.test(part) || part.length > maxLength)) {
    throw new EntryError(id, '请填写数字，多个号码用空格或逗号分隔。')
  }
  const values = (field.max === 9 ? parts.flatMap(part => [...part]) : parts).map(Number)
  if (values.some(number => number < field.min || number > field.max)) {
    throw new EntryError(id, '号码范围为 ' + field.min + '–' + field.max + '。')
  }
  return values
}

function readPositionCode(text: string, schema: EntrySchema, game: Game) {
  const width = schema.fields.length
  let parts = partsOf(text)
  if (game === 'qxc' && parts.length === 2 && /^\d{6}$/.test(parts[0])) {
    parts = [...parts[0], parts[1]]
  } else if (parts.length === 1 && /^\d+$/.test(parts[0])) {
    parts = game === 'qxc' && parts[0].length === 8
      ? [...parts[0].slice(0, 6), parts[0].slice(6)]
      : [...parts[0]]
  }
  if (parts.length !== width) {
    throw new EntryError(codeId, game === 'qxc' ? '请填写前六位和末位。末位为 10–14 时也可用空格分开。' : '请按票面顺序填写 ' + width + ' 位数字。')
  }
  return schema.fields.map((field, index) => {
    if (!(field.max > 9 ? /^\d{1,2}$/ : /^\d$/).test(parts[index]) || Number(parts[index]) > field.max) {
      throw new EntryError(codeId, field.label + '请输入 ' + field.min + '–' + field.max + ' 之间的数字。')
    }
    return { fixed: [], pool: [Number(parts[index])] }
  })
}

export function readEntry(schema: EntrySchema, game: Game, form: Form, entries: Entries): Numbers[] {
  if (schema.kind === 'positions' && form === 'single') return readPositionCode(entries[codeId] || '', schema, game)
  return schema.fields.map(field => {
    const bankKey = fixedId(field)
    const poolKey = poolId(field)
    const fixed = field.fixedMax ? readNumbers(entries[bankKey] || '', field, bankKey) : []
    if (fixed.length < field.fixedMin || fixed.length > field.fixedMax) {
      throw new EntryError(bankKey, '请填写 ' + quantity(field.fixedMin, field.fixedMax) + '胆码。')
    }
    const bankers = new Set(fixed)
    if (!field.repeatFixed && bankers.size !== fixed.length) {
      throw new EntryError(bankKey, '胆码不能重复。')
    }
    const pool = readNumbers(entries[poolKey] || '', field, poolKey)
    const total = fixed.length + pool.length
    if (!pool.length || total < field.totalMin || total > field.totalMax) {
      const count = quantity(field.fixedMax ? Math.max(1, field.totalMin - fixed.length) : field.totalMin, field.totalMax - fixed.length)
      throw new EntryError(poolKey, '请填写 ' + count + (field.fixedMax ? '拖码。' : '号码。'))
    }
    const distinct = new Set(pool).size
    if (form === 'single' && schema.kind === 'group3') {
      if (distinct !== 2) throw new EntryError(poolKey, '三个数字中须有一个出现两次，例如 112。')
    } else if (distinct !== pool.length) {
      throw new EntryError(poolKey, field.fixedMax ? '拖码不能重复。' : '号码不能重复。')
    }
    if (pool.some(number => bankers.has(number))) throw new EntryError(poolKey, '拖码不能与胆码相同。')
    return { fixed, pool }
  })
}

export function readMultiplier(text: string) {
  const value = text.normalize('NFKC').trim()
  if (!/^\d{1,2}$/.test(value) || Number(value) < 1) {
    throw new EntryError(multiplierId, '请输入 1–99 的整数。')
  }
  return Number(value)
}

export function NumberField({ id, label, hint, placeholder, value, error, change, numeric, maxLength = 400 }: {
  id: string; label: string; hint?: string; placeholder?: string; value: string; error?: EntryIssue
  change: (id: string, value: string) => void; numeric?: boolean; maxLength?: number
}) {
  const message = error?.id === id ? error.message : undefined
  return <div className="calculator-field">
    <label htmlFor={id}>{label}</label>
    <input id={id} type="text" inputMode={numeric ? 'numeric' : 'text'} autoComplete="off" spellCheck={false}
      maxLength={maxLength} placeholder={placeholder} value={value} required
      aria-invalid={message ? true : undefined} aria-describedby={message || hint ? id + '-hint' : undefined}
      onChange={event => change(id, event.target.value)} />
    {(message || hint) && <small id={id + '-hint'} className={message ? 'field-error' : undefined} role={message ? 'alert' : undefined}>{message || hint}</small>}
  </div>
}

export function EntryFields({ schema, game, form, entries, error, change }: {
  schema: EntrySchema; game: Game; form: Form; entries: Entries; error?: EntryIssue
  change: (key: string, value: string) => void
}) {
  const field = (id: string, label: string, hint: string, placeholder: string, numeric = false, maxLength = 400) =>
    <NumberField id={id} label={label} hint={hint} placeholder={placeholder} value={entries[id] || ''}
      change={change} error={error} numeric={numeric} maxLength={maxLength} />
  if (schema.kind === 'positions' && form === 'single') {
    const digitCount = schema.fields.length
    const hint = game === 'qxc' ? '依次填写前六位和末位，末位可填 0–14。两部分可用空格分开。' : '按票面顺序填写 ' + digitCount + ' 位，开头的 0 也要填。'
    return <div className="calculator-fields">
      {field(codeId, '票面号码', hint, game === 'qxc' ? '如 01234512' : '如 ' + '01234'.slice(0, digitCount), true, 32)}
    </div>
  }
  return <div className={schema.kind === 'positions' ? 'calculator-fields positions' : 'calculator-fields'}>
    {schema.fields.map(spec => {
      const hasBankers = spec.fixedMax > 0
      const group3Single = schema.kind === 'group3' && form === 'single'
      const group6Single = schema.kind === 'group6' && form === 'single'
      const example = group3Single ? '112' : group6Single ? '123' : Array.from({ length: spec.totalMin }, (_, i) => spec.min + i).join(' ')
      const bounds = spec.min + '–' + spec.max
      const poolHint = hasBankers
        ? '号码范围 ' + bounds + '，与胆码合计 ' + quantity(spec.totalMin, spec.totalMax)
        : '号码范围 ' + bounds + '，填 ' + quantity(spec.totalMin, spec.totalMax)
      return <div className={'calculator-zone' + (hasBankers ? ' has-bankers' : '')} key={spec.label}>
        {hasBankers && field(fixedId(spec), spec.label + '胆码', '填 ' + quantity(spec.fixedMin, spec.fixedMax) + (spec.repeatFixed ? '，可重复填同一胆码' : '，每注保留'), '填胆码', false, 16)}
        {field(poolId(spec), spec.label + (hasBankers ? '拖码' : ''), poolHint, hasBankers ? '填拖码' : '如 ' + example,
          group3Single || group6Single || spec.totalMax === 1)}
      </div>
    })}
  </div>
}
