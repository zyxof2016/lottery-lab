import { useEffect, useState } from 'react'
import { api, games } from './shared'
import type { Numbers } from './calculator-entry'
import type { DrawNumbers, Form, Game, Ticket, TicketStructure } from './types'

type Manual = { kind: 'manual'; groups: Numbers[]; labels: string[] }
type Recommendation = { kind: 'recommendation'; tickets: Ticket[]; name: string; version: string; structure?: TicketStructure; baseCount?: number }

export type Purchase = {
  game: Game; issue: string; play: string; form: Form; multiplier: number; numbers: Manual | Recommendation
}
export type Settlement = { revision: number; wins: number; knownPrize: number; prize: number | null; draw?: DrawNumbers }
export type WinningCombination = { index: number; ticket: Ticket; grade: string; prize: number | null }
export type WinningPage = { offset: number; pageSize: number; total: number; rows: WinningCombination[] }
type Check = { count: number; cost: number; settlement: Settlement | null }
export type PurchaseRecord = Purchase & Check & { id: string; savedAt: string; paid: number; received: number | null }

const storageKey = 'lottery-lab.purchase-ledger.v1'
const backupKey = storageKey + '.last-export'
const forms: Form[] = ['single', 'multiple', 'multiple_front', 'multiple_back', 'multiple_both', 'dantuo', 'dantuo_front', 'dantuo_back', 'dantuo_both']

export function readAmount(text: string, fallback: number | null) {
  const value = text.normalize('NFKC').trim()
  if (!value) return fallback
  if (!/^\d{1,9}(?:\.\d{1,2})?$/.test(value)) throw new Error('金额请填写非负数字，最多两位小数。')
  const [whole, fraction = ''] = value.split('.')
  return Number(whole) * 100 + Number(fraction.padEnd(2, '0'))
}

export function checkPurchase(purchase: Purchase, signal?: AbortSignal, winningOffset?: number) {
  const { game, issue, play, form, multiplier, numbers } = purchase
  const selection = numbers.kind === 'manual'
    ? { kind: numbers.kind, groups: numbers.groups }
    : { kind: numbers.kind, tickets: numbers.tickets }
  const path = '/api/ledger/check' + (winningOffset == null ? '' : '?winningOffset=' + winningOffset)
  return api<Check & { winningPage?: WinningPage }>(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ game, issue, play, form, multiplier, numbers: selection }),
    signal,
  })
}

const integer = (value: unknown, minimum = 0) =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= minimum
const object = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null
const digits = (value: unknown): value is number[] =>
  Array.isArray(value) && value.length <= 80 && value.every(n => integer(n) && n <= 80)
const groups = (value: unknown): value is Numbers[] =>
  Array.isArray(value) && value.length > 0 && value.length <= 7 && value.every(row => object(row) && digits(row.fixed) && digits(row.pool))
const tickets = (value: unknown, allowLargePreset: boolean): value is Ticket[] =>
  Array.isArray(value) && value.length > 0 && (value.length <= 512 || (allowLargePreset && value.length === 792)) &&
  value.every(row => object(row) && digits(row.main) && digits(row.extra))

function validRecord(value: unknown): value is PurchaseRecord {
  if (!object(value) || typeof value.id !== 'string' || !/^[a-f\d-]{36}$/.test(value.id) ||
    typeof value.savedAt !== 'string' || !Number.isFinite(Date.parse(value.savedAt)) ||
    typeof value.game !== 'string' || !Object.hasOwn(games, value.game) ||
    typeof value.issue !== 'string' || !/^\d{5,7}$/.test(value.issue) ||
    typeof value.play !== 'string' || !/^[a-z\d]+$/.test(value.play) ||
    !forms.includes(value.form as Form) ||
    typeof value.multiplier !== 'number' || !integer(value.multiplier, 1) || value.multiplier > 99 ||
    !integer(value.count, 1) || !integer(value.cost, 1) || !integer(value.paid) ||
    (value.received !== null && !integer(value.received))) return false
  const settlement = value.settlement
  if (settlement !== null && (!object(settlement) || !integer(settlement.revision, 1) || !integer(settlement.wins) ||
    !integer(settlement.knownPrize) || (settlement.prize !== null && !integer(settlement.prize)))) return false
  if (object(settlement) && settlement.draw !== undefined) {
    const draw = settlement.draw
    if (!object(draw) || !digits(draw.main) || !digits(draw.extra) ||
      (draw.special !== null && (!integer(draw.special, 1) || Number(draw.special) > 80))) return false
  }
  const numbers = value.numbers
  if (!object(numbers)) return false
  if (numbers.kind === 'manual') {
    return groups(numbers.groups) && Array.isArray(numbers.labels) && numbers.labels.length === numbers.groups.length &&
      numbers.labels.every(label => typeof label === 'string')
  }
  const allowLargePreset = value.game === 'kl8' && value.play === 'pick7' && value.form === 'dantuo'
  if (numbers.kind !== 'recommendation' || !tickets(numbers.tickets, allowLargePreset) ||
    typeof numbers.name !== 'string' || typeof numbers.version !== 'string') return false
  const structure = numbers.structure
  if (numbers.baseCount !== undefined && (typeof numbers.baseCount !== 'number' || !integer(numbers.baseCount, 1)
    || numbers.baseCount >= numbers.tickets.length || !structure)) return false
  return structure === undefined || (object(structure) && typeof structure.label === 'string' &&
    Array.isArray(structure.zones) && structure.zones.length > 0 && structure.zones.length <= 7 &&
    structure.zones.every(zone => object(zone) && digits(zone.fixed) && digits(zone.pool) && typeof zone.label === 'string' && integer(zone.take)))
}

function decodeBook(text: string): PurchaseRecord[] {
  let book: unknown
  try {
    book = JSON.parse(text)
  } catch {
    throw new Error('账本文件格式无效。')
  }
  if (!object(book) || book.version !== 1 || !Array.isArray(book.records) || !book.records.every(validRecord)) {
    throw new Error('账本文件格式无效。')
  }
  return book.records
}

const encodeBook = (records: PurchaseRecord[]) => JSON.stringify({ version: 1, records }, null, 2)

function readBook() {
  const text = localStorage.getItem(storageKey)
  return text ? decodeBook(text) : []
}

function loadBook() {
  try {
    return { records: readBook(), error: '' }
  } catch {
    return { records: [], error: '当前浏览器的账本无法读取。' }
  }
}

export function useLedger() {
  const [book, setBook] = useState(loadBook)
  const [deleted, setDeleted] = useState<PurchaseRecord[]>([])
  const [lastExport, setLastExport] = useState(() => {
    try { return localStorage.getItem(backupKey) } catch { return null }
  })

  useEffect(() => {
    if (!deleted.length) return
    const timer = window.setTimeout(() => setDeleted([]), 12_000)
    return () => clearTimeout(timer)
  }, [deleted])

  useEffect(() => {
    function reload(event: StorageEvent) {
      if (event.key === storageKey || event.key === null) setBook(loadBook())
      if (event.key === backupKey || event.key === null) setLastExport(event.newValue)
    }
    window.addEventListener('storage', reload)
    return () => window.removeEventListener('storage', reload)
  }, [])

  function change(update: (current: PurchaseRecord[]) => PurchaseRecord[]) {
    try {
      const records = update(readBook())
      localStorage.setItem(storageKey, encodeBook(records))
      setBook({ records, error: '' })
    } catch {
      throw new Error('无法保存到账本。请检查浏览器存储设置或可用空间。')
    }
  }

  async function add(purchase: Purchase, paid: number | null) {
    const check = await checkPurchase(purchase)
    const record: PurchaseRecord = {
      ...purchase, ...check, id: crypto.randomUUID(), savedAt: new Date().toISOString(),
      paid: paid ?? check.cost, received: null,
    }
    change(current => [record, ...current])
    return record
  }

  function edit(id: string, paid: number, received: number | null) {
    change(current => current.map(row => row.id === id ? { ...row, paid, received } : row))
  }

  function remove(id: string) {
    let removed: PurchaseRecord | undefined
    change(current => {
      removed = current.find(row => row.id === id)
      return current.filter(row => row.id !== id)
    })
    if (removed) setDeleted([...deleted, removed])
  }

  function undoRemove() {
    const row = deleted.at(-1)
    if (!row) return
    change(current => current.some(item => item.id === row.id) ? current :
      [...current, row].sort((a, b) => b.savedAt.localeCompare(a.savedAt)))
    setDeleted(deleted.slice(0, -1))
  }

  async function restore(file: File) {
    if (file.size > 5_000_000) throw new Error('账本备份文件过大。')
    const rows = decodeBook(await file.text())
    let added = 0
    change(current => {
      const existing = new Set(current.map(row => row.id))
      const restored = rows.filter(row => {
        if (existing.has(row.id)) return false
        existing.add(row.id)
        return true
      })
      added = restored.length
      return [...current, ...restored].sort((a, b) => b.savedAt.localeCompare(a.savedAt))
    })
    return added
  }

  function download() {
    const url = URL.createObjectURL(new Blob([encodeBook(book.records)], { type: 'application/json' }))
    const link = document.createElement('a')
    link.href = url
    const timestamp = new Date().toISOString()
    link.download = 'lottery-lab-ledger-' + timestamp.slice(0, 10) + '.json'
    link.click()
    setLastExport(timestamp)
    try { localStorage.setItem(backupKey, timestamp) } catch { /* Export works without metadata. */ }
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
  }

  return { ...book, add, edit, remove, undoRemove, deleted: deleted.at(-1), lastExport, restore, download }
}

export type Ledger = ReturnType<typeof useLedger>
