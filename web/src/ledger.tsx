import { useEffect, useRef, useState } from 'react'
import { ChevronDown, Download, Plus, WalletCards } from 'lucide-react'
import { EditPurchaseDialog, ManualPurchaseDialog } from './ledger-entry'
import { checkPurchase, type Ledger, type PurchaseRecord, type Settlement } from './ledger-store'
import { Empty, Balls, fullTime, games, pad, PanelHeading, StructureSummary } from './shared'
import type { Game, GameOverview } from './types'

const currency = new Intl.NumberFormat('zh-CN', { style: 'currency', currency: 'CNY' })
const money = (cents: number | null) => cents === null ? '待公布' : currency.format(cents / 100)

function useSettlement(records: PurchaseRecord[], overview: GameOverview[] | undefined) {
  const [results, setResults] = useState<Record<string, Settlement | null>>({})
  const [problem, setProblem] = useState(false)
  const [refresh, setRefresh] = useState(0)
  const syncKey = JSON.stringify(overview?.map(game => [game.game, game.latest?.issue, game.latest?.observedAt, game.sync.succeededAt]))
  useEffect(() => {
    const known: [Game, string | null][] = JSON.parse(syncKey || '[]')
    const latest = new Map(known.map(([game, issue]) => [game, issue]))
    const pending = records.filter(row => (latest.get(row.game) ?? '') >= row.issue)
    const request = new AbortController()
    setProblem(false)

    async function refreshAll() {
      let failed = false
      for (let offset = 0; offset < pending.length && !request.signal.aborted; offset += 4) {
        const batch = pending.slice(offset, offset + 4)
        const responses = await Promise.allSettled(batch.map(row => checkPurchase(row, request.signal)))
        if (request.signal.aborted) return
        const values: Record<string, Settlement | null> = {}
        responses.forEach((response, index) => {
          if (response.status === 'fulfilled') values[batch[index].id] = response.value.settlement
          else failed = true
        })
        setResults(current => ({ ...current, ...values }))
      }
      if (!request.signal.aborted) setProblem(failed)
    }

    void refreshAll()
    return () => request.abort()
  }, [records, syncKey, refresh])
  return { results, problem, retry: () => setRefresh(value => value + 1) }
}

export function LedgerPage({ ledger, game, overview, notice }: {
  ledger: Ledger; game: Game; overview?: GameOverview[]; notice: (message: string) => void
}) {
  const [manual, setManual] = useState(false)
  const [editing, setEditing] = useState<PurchaseRecord>()
  const [gameFilter, setGameFilter] = useState<Game | ''>('')
  const [origin, setOrigin] = useState('')
  const [limit, setLimit] = useState(20)
  const fileInput = useRef<HTMLInputElement>(null)
  const { results, problem, retry } = useSettlement(ledger.records, overview)
  const rows = ledger.records.filter(row =>
    (!gameFilter || row.game === gameFilter) && (!origin || row.numbers.kind === origin))
  const totals = rows.reduce((summary, row) => {
    summary.paid += row.paid
    summary.received += row.received ?? 0
    const settlement = results[row.id] ?? row.settlement
    if (row.received === null && settlement?.knownPrize) summary.unclaimed += settlement.knownPrize
    return summary
  }, { paid: 0, received: 0, unclaimed: 0 })

  async function restore(file: File | undefined) {
    if (!file) return
    try {
      const count = await ledger.restore(file)
      notice(count ? '已导入 ' + count + ' 笔记录。' : '这些记录已在账本中。')
    } catch (error) {
      notice(error instanceof Error ? error.message : '无法导入账本。')
    } finally {
      if (fileInput.current) fileInput.current.value = ''
    }
  }

  function deleteRecord(row: PurchaseRecord) {
    if (!window.confirm('删除第 ' + row.issue + ' 期这笔购买记录？')) return
    try {
      ledger.remove(row.id)
      notice('已删除这笔记录。')
    } catch (error) {
      notice(error instanceof Error ? error.message : '删除失败。')
    }
  }

  return <>
    <header className="page-intro ledger-intro">
      <div><h1>购彩账本</h1><p>记录实际买的票，开奖后核对奖额，兑奖后登记到账。</p></div>
      <button type="button" className="ledger-primary" onClick={() => setManual(true)}><Plus size={17} />记录自选票</button>
    </header>
    {ledger.error && <div className="inline-alert" role="alert">{ledger.error}</div>}
    <div className="panel control-strip ledger-filters">
      <label><span>彩种</span><select aria-label="彩种" value={gameFilter} onChange={event => { setGameFilter(event.target.value as Game | ''); setLimit(20) }}>
        <option value="">全部彩种</option>{(Object.keys(games) as Game[]).map(id => <option key={id} value={id}>{games[id].label}</option>)}
      </select></label>
      <label><span>来源</span><select aria-label="来源" value={origin} onChange={event => { setOrigin(event.target.value); setLimit(20) }}>
        <option value="">全部来源</option><option value="recommendation">推荐</option><option value="manual">自选</option>
      </select></label>
      <div className="ledger-tools">
        <button type="button" className="secondary" onClick={ledger.download} disabled={!ledger.records.length}><Download size={15} />导出备份</button>
        <button type="button" className="text-button" onClick={() => fileInput.current?.click()}>导入备份</button>
        <input type="file" accept=".json,application/json" hidden ref={fileInput} onChange={event => void restore(event.target.files?.[0])} />
      </div>
    </div>
    <dl className="ledger-totals" aria-label="当前筛选汇总">
      {([
        ['实付合计', totals.paid], ['实际到账', totals.received],
        ['现金净额', totals.received - totals.paid], ['待兑已知税前奖额', totals.unclaimed],
      ] as const).map(([label, value]) =>
        <div className="panel" key={label}><dt>{label}</dt><dd>{money(value)}</dd></div>)}
    </dl>
    <section className="panel ledger-list">
      <PanelHeading title="购买记录" meta={rows.length + ' 笔 · 账本保存在当前浏览器'} action={<span className="feature-icon"><WalletCards size={18} /></span>} />
      {problem && <div className="inline-alert ledger-check-alert" role="status">部分奖额暂未核对。<button type="button" className="text-button" onClick={retry}>重新核对</button></div>}
      {rows.length ? <>
        {rows.slice(0, limit).map(row => {
          const result = results[row.id] ?? row.settlement
          const latestIssue = overview?.find(item => item.game === row.game)?.latest?.issue
          return <PurchaseRow key={row.id} row={row} result={result}
            historical={!!latestIssue && latestIssue >= row.issue} checked={Object.hasOwn(results, row.id)} checkFailed={problem}
            labels={overview?.find(item => item.game === row.game)?.plays} edit={() => setEditing(row)} remove={() => deleteRecord(row)} />
        })}
        {limit < rows.length && <div className="panel-tail"><button type="button" className="secondary" onClick={() => setLimit(value => value + 20)}>加载更多记录</button></div>}
      </> : <Empty title={ledger.records.length ? '没有匹配的购买记录' : '还没有购买记录'}>
        {ledger.records.length ? '调整筛选查看其他记录。' : '自选票可直接录入，推荐票在方案里点「记为已购」。'}
      </Empty>}
    </section>
    {manual && <ManualPurchaseDialog game={gameFilter || game} overview={overview} ledger={ledger} close={() => setManual(false)} onSaved={() => {
      setManual(false)
      setGameFilter('')
      setOrigin('')
      setLimit(20)
      notice('自选票已记到账本。')
    }} />}
    {editing && <EditPurchaseDialog row={editing} ledger={ledger} close={() => setEditing(undefined)} />}
  </>
}

function PurchaseRow({ row, result, historical, checked, checkFailed, labels, edit, remove }: {
  row: PurchaseRecord; result: Settlement | null; historical: boolean; checked: boolean; checkFailed: boolean
  labels?: GameOverview['plays']; edit: () => void; remove: () => void
}) {
  const play = labels?.find(item => item.id === row.play)
  const form = play?.forms.find(item => item.id === row.form)?.label
  const source = row.numbers.kind === 'recommendation' ? '推荐 · ' + row.numbers.name : '自选'
  let status = '待开奖'
  if (row.received !== null) status = '已登记到账'
  else if (result) status = result.prize === null ? '奖额待公布' : result.wins > 0 ? '待兑奖' : '未中奖'
  else if (historical) status = checked ? '暂无该期开奖' : checkFailed ? '待重新核对' : '正在核对'

  return <details className="ledger-row">
    <summary>
      <div><strong>{games[row.game].label} · 第 {row.issue} 期</strong><small>{source}</small></div>
      <div><span className={result?.wins || row.received !== null ? 'ledger-status win' : 'ledger-status'}>{status}</span><strong>{money(row.paid)}</strong></div>
      <ChevronDown size={16} className="ticket-chevron" aria-hidden="true" />
    </summary>
    <div className="ledger-row-detail">
      <dl className="ledger-detail-stats">
        <div><dt>票型</dt><dd>{[labels && labels.length > 1 ? play?.label : undefined, form || (row.form === 'single' ? '单式' : '组合票')].filter(Boolean).join(' · ')}</dd></div>
        <div><dt>组合和倍数</dt><dd>{row.count} 组 × {row.multiplier} 倍</dd></div>
        <div><dt>官方税前奖金</dt><dd>{result ? result.prize === null && result.knownPrize ? money(result.knownPrize) + ' + 待公布' : money(result.prize) : '—'}</dd></div>
        <div><dt>实际到账</dt><dd>{row.received === null ? '未登记' : money(row.received)}</dd></div>
      </dl>
      {row.numbers.kind === 'recommendation' ? <>
        {row.numbers.structure && <StructureSummary structure={row.numbers.structure} game={row.game} />}
        {!row.numbers.structure && <ol className="ledger-number-list">{row.numbers.tickets.map((ticket, i) =>
          <li key={i}><span>第 {i + 1} 组</span><Balls game={row.game} ticket={ticket} size="small" /></li>)}</ol>}
      </> : <ul className="ledger-number-list">{row.numbers.groups.map((group, index) => {
        const format = (values: number[]) => values.map(n => pad(n, row.game)).join(' ')
        return <li key={index}><span>{row.numbers.kind === 'manual' && row.numbers.labels[index]}</span>
          <strong>{group.fixed.length ? '胆码 ' + format(group.fixed) + ' · 拖码 ' : ''}{format(group.pool)}</strong>
        </li>
      })}</ul>}
      <p className="ledger-context">记账于 {fullTime(row.savedAt)}{row.numbers.kind === 'recommendation' ? ' · ' + row.numbers.version : ''}</p>
      <div className="ledger-row-actions">
        <button type="button" className="secondary" onClick={edit}>{row.received === null && result?.wins ? '记录兑奖到账' : '修改实际流水'}</button>
        <button type="button" className="text-button ledger-delete" onClick={remove}>删除记录</button>
      </div>
    </div>
  </details>
}
