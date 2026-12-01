import { useEffect, useState } from 'react'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import type { Numbers } from './calculator-entry'
import { checkPurchase, type PurchaseRecord, type Settlement, type WinningCombination, type WinningPage } from './ledger-store'
import { Balls, games, StructureSummary } from './shared'
import type { DrawNumbers, Game, Ticket, TicketStructure } from './types'

type PageResult = { offset: number; page?: WinningPage; draw?: DrawNumbers; error?: string }

function enteredTicket(game: Game, groups: Numbers[]): Ticket {
  if (groups.length > 2) {
    const digits = groups.flatMap(group => group.pool)
    const positions = games[game].positions.length
    return { main: digits.slice(0, positions), extra: digits.slice(positions) }
  }
  return { main: groups[0]?.pool ?? [], extra: groups[1]?.pool ?? [] }
}

function ticketStructure(row: PurchaseRecord, formLabel: string): TicketStructure | undefined {
  if (row.numbers.kind === 'recommendation') return row.numbers.structure
  if (row.form === 'single') return undefined
  const { groups, labels } = row.numbers
  const kind = groups.length > 2 ? 'positions' : row.play === 'group3' || row.play === 'group6' ? row.play :
    row.game === 'fc3d' ? 'ordered_dantuo' : 'sets'
  return {
    label: formLabel,
    kind,
    zones: groups.map((group, index) => ({
      label: labels[index],
      fixed: group.fixed,
      pool: group.pool,
      take: 0,
    })),
  }
}

export function LedgerNumbers({ row, result, formLabel, formatMoney }: {
  row: PurchaseRecord; result: Settlement | null; formLabel: string; formatMoney: (cents: number | null) => string
}) {
  const [offset, setOffset] = useState(0)
  const [fetched, setFetched] = useState<PageResult>()
  const [retry, setRetry] = useState(0)
  const shouldFetch = !!result?.wins && !!result.draw
  useEffect(() => {
    if (!shouldFetch) return
    const controller = new AbortController()
    checkPurchase(row, controller.signal, offset).then(response => {
      if (!controller.signal.aborted) setFetched({ offset, page: response.winningPage, draw: response.settlement?.draw })
    }).catch(error => {
      if (!controller.signal.aborted) setFetched(current => ({
        offset, page: current?.page, draw: current?.draw,
        error: error instanceof Error ? error.message : '无法读取中奖组合。',
      }))
    })
    return () => controller.abort()
  }, [row, offset, shouldFetch, retry])

  const data = fetched?.offset === offset ? fetched : undefined
  const draw = fetched?.draw ?? result?.draw
  const structure = ticketStructure(row, formLabel)
  const tickets = row.numbers.kind === 'recommendation' ? row.numbers.tickets :
    structure ? [] : [enteredTicket(row.game, row.numbers.groups)]
  const separateAwards = !!structure || tickets.length > 12
  const awards = new Map(data?.page?.rows.map(item => [item.index, item]))
  const grouped = row.play === 'group3' || row.play === 'group6'
  const page = fetched?.page
  const loading = shouldFetch && !data

  function award(item: WinningCombination) {
    return <strong className="ledger-combo-award">{item.grade} · {formatMoney(item.prize)}</strong>
  }

  return <div className="ledger-ticket-numbers">
    {draw && <>
      <div className="ledger-draw">
        <strong>本期开奖号码</strong><Balls game={row.game} ticket={draw} size="small" />
      </div>
      <p className="ledger-number-legend">
        <span><i aria-hidden="true" />命中开奖号码</span>
        {draw.special != null && <span><i className="special" aria-hidden="true" />命中特别号码</span>}
      </p>
    </>}
    {structure ? <StructureSummary structure={structure} game={row.game} winning={draw} /> :
      <ol className="ledger-number-list ledger-bought-lines" aria-label="票面号码">
        {tickets.map((ticket, index) => {
          const win = !separateAwards && awards.get(index + 1)
          return <li key={index} className={win ? 'ledger-winning-line' : undefined}>
            <span>{row.numbers.kind === 'manual' ? '票面号码' : '第 ' + (index + 1) + ' 组'}</span>
            <Balls game={row.game} ticket={ticket} winning={draw} grouped={grouped} size="small" />
            {win && award(win)}
          </li>
        })}
      </ol>}
    {loading && !page && <p className="ledger-context" role="status">正在读取中奖组合。</p>}
    {data?.error && <p className="ledger-context" role="status">
      {data.error} <button type="button" className="text-button" onClick={() => {
        setFetched(current => current && { ...current, offset: -1 })
        setRetry(value => value + 1)
      }}>重试</button>
    </p>}
    {separateAwards && !!page?.rows.length && <section className="ledger-winning-list" aria-label="中奖组合">
      <div className="ledger-winning-heading"><h3>中奖组合</h3><span>{page.total.toLocaleString('zh-CN')} 组</span></div>
      <ol className="ledger-number-list">{page.rows.map(item => <li className="ledger-winning-line" key={item.index}>
        <span>第 {item.index} 组</span><Balls game={row.game} ticket={item.ticket} winning={draw} grouped={grouped} size="small" />
        {award(item)}
      </li>)}</ol>
      {page.total > page.pageSize && <div className="ledger-winning-pages">
        <button type="button" className="secondary" disabled={loading || page.offset === 0} onClick={() => setOffset(page.offset - page.pageSize)}>
          <ChevronLeft size={15} />上一页
        </button>
        <span aria-live="polite">{loading ? '读取中' : Math.floor(page.offset / page.pageSize) + 1 + ' / ' + Math.ceil(page.total / page.pageSize)}</span>
        <button type="button" className="secondary" disabled={loading || page.offset + page.pageSize >= page.total} onClick={() => setOffset(page.offset + page.pageSize)}>
          下一页<ChevronRight size={15} />
        </button>
      </div>}
    </section>}
  </div>
}
