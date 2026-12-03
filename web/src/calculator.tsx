import { useEffect, useRef, useState, type FormEvent } from 'react'
import { BookOpen, Calculator, ChevronDown, ChevronLeft, ChevronRight, ExternalLink } from 'lucide-react'
import { PageIntro, type Navigate } from './pages'
import { api, Balls, Empty, FormSelect, formOptions, games, money, PanelHeading, PlaySelect, useRemote } from './shared'
import { EntryError, EntryFields, multiplierId, NumberField, readEntry, readMultiplier, type Entries, type EntryIssue, type EntrySchema } from './calculator-entry'
import type { Draw, Form, Game, GameOverview, Outcome, Ticket } from './types'

type Setup = {
  schema: EntrySchema
  guide: { summary: string; note: string | null; source: string; tiers: { label: string; condition: string }[] }
  draw: Draw | null
}
type Calculation = {
  draw: Draw; count: number; multiplier: number; cost: number; wins: number; totalPrize: number | null; knownPrize: number; pending: number
  grades: { label: string; count: number; known: number; pending: number }[]
  rows: { ticket: Ticket; outcome: Outcome }[]
}
const pageSize = 20

function focusAt(element: HTMLElement | null, block: ScrollLogicalPosition = 'nearest') {
  element?.focus({ preventScroll: true })
  element?.scrollIntoView({ block })
}

export function CalculatorPage({ game, issue: requestedIssue, overview, version, navigate }: {
  game: Game; issue?: string; overview?: GameOverview; version: string; navigate: Navigate
}) {
  const [play, setPlay] = useState(games[game].defaultPlay)
  const [form, setForm] = useState<Form>('single')
  const [selection, setSelection] = useState(requestedIssue || '')
  const [inputs, setInputs] = useState<Entries>({})
  const [multiplier, setMultiplier] = useState('1')
  const [report, setReport] = useState<Calculation>()
  const [error, setError] = useState('')
  const [fieldError, setFieldError] = useState<EntryIssue>()
  const [busy, setBusy] = useState(false)
  const request = useRef<AbortController>(null)
  const formElement = useRef<HTMLFormElement>(null)
  const formError = useRef<HTMLDivElement>(null)
  const guideHeading = useRef<HTMLHeadingElement>(null)
  useEffect(() => () => request.current?.abort(), [])

  const recent = useRemote<Draw[]>('/api/draws?game=' + game + '&limit=120', version)
  const latestIssue = recent.data?.[0]?.issue || overview?.latest?.issue || ''
  useEffect(() => {
    if (latestIssue) setSelection(current => current || latestIssue)
  }, [latestIssue])
  const issue = selection || latestIssue
  const setupPath = '/api/calculator?' + new URLSearchParams({ game, play, form }).toString()
  const setup = useRemote<Setup>(setupPath)
  const period = useRemote<Setup>(issue ? setupPath + '&issue=' + issue : null, version)
  const schema = setup.data?.schema ?? period.data?.schema
  const guide = issue ? period.data?.guide : setup.data?.guide
  const draw = period.data?.draw ?? recent.data?.find(row => row.issue === issue)
  const grouped = play === 'group3' || play === 'group6'
  const bankers = schema?.fields.some(field => field.fixedMax > 0)
  const unavailable = period.error || setup.error || (draw ? null : recent.error)

  useEffect(() => {
    if (fieldError) focusAt(document.getElementById(fieldError.id), 'center')
    else if (error) focusAt(formError.current)
  }, [error, fieldError])

  function clearResult() {
    request.current?.abort()
    request.current = null
    setBusy(false)
    setReport(undefined)
    setError('')
    setFieldError(undefined)
  }

  function changeEntry(id: string, value: string) {
    clearResult()
    if (!selection && issue) setSelection(issue)
    if (id === multiplierId) setMultiplier(value)
    else setInputs(current => ({ ...current, [id]: value }))
  }

  function nextTicket() {
    clearResult()
    setInputs({})
    setMultiplier('1')
    focusAt(formElement.current?.querySelector('input') ?? null)
  }

  async function onSubmit(event: FormEvent) {
    event.preventDefault()
    if (!schema || !draw || busy) return
    clearResult()
    setSelection(issue)
    let groups
    let times
    try {
      groups = readEntry(schema, game, form, inputs)
      times = readMultiplier(multiplier)
    } catch (error) {
      if (error instanceof EntryError) setFieldError(error)
      else setError('请检查票面号码后重试。')
      return
    }
    const controller = new AbortController()
    request.current = controller
    setBusy(true)
    try {
      const result = await api<Calculation>('/api/calculator', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ game, play, form, issue, groups, multiplier: times }),
        signal: controller.signal,
      })
      if (!controller.signal.aborted) setReport(result)
    } catch (error) {
      if (!controller.signal.aborted) setError(error instanceof Error ? error.message : '算奖失败，请重试。')
    } finally {
      if (!controller.signal.aborted) {
        request.current = null
        setBusy(false)
      }
    }
  }

  return <>
    <PageIntro title="算奖工具" description="输入票面号码，按指定期次的官方开奖逐注核对。" game={game} navigate={navigate} page="calculator" />
    <div className="calculator-layout">
      <section className="panel calculator-entry">
        <PanelHeading title="填写彩票" action={guide && <button type="button" className="text-button calculator-guide-jump" onClick={() => focusAt(guideHeading.current)}><BookOpen size={15} />查看玩法</button>} />
        <div className="calculator-controls control-strip">
          <label><span>开奖期次</span><select aria-label="开奖期次" value={issue} onChange={event => { clearResult(); setSelection(event.target.value) }} disabled={!issue && !recent.data?.length}>
            {!issue && <option value="">{recent.loading ? '加载开奖中' : '暂无已开奖期次'}</option>}
            {issue && !recent.data?.some(item => item.issue === issue) && <option value={issue}>第 {issue} 期</option>}
            {recent.data?.map(item => <option key={item.issue} value={item.issue}>{item.issue === latestIssue ? '最新 · ' : ''}第 {item.issue} 期 · {item.date}</option>)}
          </select></label>
          <PlaySelect game={game} options={overview?.plays} value={play} onChange={value => {
            clearResult()
            setPlay(value)
            if (!formOptions(overview, value).some(option => option.id === form)) setForm('single')
          }} />
          <FormSelect forms={formOptions(overview, play)} value={form} onChange={value => {
            clearResult()
            setForm(value)
          }} />
        </div>
        {unavailable && <div className="inline-alert calculator-message" role="alert">{unavailable}</div>}
        {schema ? <form ref={formElement} className="calculator-form" noValidate onSubmit={onSubmit}>
          {(bankers || form !== 'single') && <p className="calculator-instruction">{bankers
            ? '每注保留胆码，拖码补足其余号码。'
            : '在需要复式的号码区或位置填多个号码。'} 多个号码用空格或逗号分隔。</p>}
          <EntryFields schema={schema} game={game} form={form} entries={inputs} error={fieldError} change={changeEntry} />
          <div className="calculator-options">
            <NumberField id={multiplierId} label="票面倍数" value={multiplier} change={changeEntry} error={fieldError} numeric maxLength={4} />
            <span>每注 {money(schema.unitCost)}</span>
          </div>
          {error && <div className="inline-alert" ref={formError} tabIndex={-1} role="alert">{error}</div>}
          <div className="calculator-submit">
            <button className="primary" type="submit" disabled={!draw || busy}><Calculator size={17} />{busy ? '正在核算' : '计算奖金'}</button>
            {draw && <details className="calculator-draw">
              <summary>查看开奖号码<ChevronDown size={15} /></summary>
              <div className="calculator-draw-content">
                <Balls game={game} ticket={draw} size="small" />
                <a className="text-button" href={draw.source} target="_blank" rel="noreferrer">官方公告 <ExternalLink size={13} /></a>
              </div>
            </details>}
            {!draw && !unavailable && <span>{recent.loading || period.loading ? '正在加载开奖' : '请选择已开奖的期次'}</span>}
          </div>
        </form> : setup.loading && <Empty title="正在加载玩法" loading />}
      </section>

      {report?.draw.issue === issue && <ResultPanel report={report} game={game} grouped={grouped}
        outdated={draw != null && draw.revision > report.draw.revision} nextTicket={nextTicket} />}
      {guide && <section className="panel calculator-guide">
        <div className="panel-heading">
          <h2 ref={guideHeading} tabIndex={-1}>玩法介绍</h2><span className="feature-icon"><BookOpen size={18} /></span>
        </div>
        <div className="calculator-guide-body">
          <p>{guide.summary}</p>
          {guide.note && <p>{guide.note}</p>}
          <dl>{guide.tiers.map(tier => <div key={tier.label}><dt>{tier.label}</dt><dd>{tier.condition}</dd></div>)}</dl>
          <a className="text-button" href={guide.source} target="_blank" rel="noreferrer">查看官方规则 <ExternalLink size={14} /></a>
        </div>
      </section>}
    </div>
  </>
}

function ResultPanel({ report, game, grouped, outdated, nextTicket }: {
  report: Calculation; game: Game; grouped: boolean; outdated: boolean; nextTicket: () => void
}) {
  const heading = useRef<HTMLHeadingElement>(null)
  const [page, setPage] = useState(0)
  const mixed = report.wins > 0 && report.wins < report.count
  const [winsOnly, setWinsOnly] = useState(mixed)
  useEffect(() => {
    heading.current?.focus({ preventScroll: true })
    heading.current?.scrollIntoView({ block: 'start' })
  }, [report])

  const rows = report.rows.map((row, index) => ({ ...row, index })).filter(row => !winsOnly || row.outcome.grade != null)
  const pages = Math.ceil(rows.length / pageSize)
  const times = report.multiplier
  const prize = report.totalPrize ?? report.knownPrize
  const detail = <>
    {mixed && <div className="calculator-results-heading">
      <label><input type="checkbox" checked={winsOnly} onChange={event => { setWinsOnly(event.target.checked); setPage(0) }} />只看中奖</label>
    </div>}
    <ol className="calculator-rows">
      {rows.slice(page * pageSize, (page + 1) * pageSize).map(({ ticket, outcome, index }) => <li key={index}>
        <span className="ticket-index">第 {index + 1} 组</span>
        <Balls game={game} ticket={ticket} grouped={grouped} winning={report.draw} size="small" />
        <span className={'ticket-outcome' + (outcome.grade ? ' won' : '')}>{outcome.grade ? outcome.grade + ' · ' + (outcome.prize == null ? '待公布' : money(outcome.prize * times)) : '未中奖'}</span>
      </li>)}
    </ol>
    {pages > 1 && <div className="panel-tail split calculator-pagination">
      <button className="secondary" type="button" disabled={!page} onClick={() => setPage(value => value - 1)}><ChevronLeft size={15} />上一页</button>
      <span aria-live="polite">{page + 1} / {pages}</span>
      <button className="secondary" type="button" disabled={page + 1 >= pages} onClick={() => setPage(value => value + 1)}>下一页<ChevronRight size={15} /></button>
    </div>}
  </>
  return <section className="panel calculator-result" aria-labelledby="calculator-result-heading">
    <div className="panel-heading">
      <div><h2 id="calculator-result-heading" ref={heading} tabIndex={-1}>算奖结果</h2>
        <p>第 {report.draw.issue} 期 · {report.draw.date}</p>
      </div>
      <button type="button" className="secondary" onClick={nextTicket}>核对下一张</button>
    </div>
    <div className={'calculator-verdict' + (report.wins ? ' has-wins' : '')}>
      <div>
        <span>{report.wins ? (report.pending ? '已核算奖金' : '税前奖金') : '核对结果'}</span>
        <strong>{report.wins ? (report.pending === report.wins ? '奖金待公布' : money(prize)) : '未中奖'}</strong>
      </div>
      <span>{report.wins > 0 ? '中奖 ' + (report.wins * times).toLocaleString('zh-CN') + ' 注' : ''}</span>
    </div>
    <dl className="calculator-summary">
      <div><dt>展开组合</dt><dd>{report.count.toLocaleString('zh-CN')} 组{times > 1 && ' × ' + times + ' 倍'}</dd></div>
      <div><dt>票面金额</dt><dd>{money(report.cost)}</dd></div>
    </dl>
    {outdated && <p className="calculator-pending" role="status">本期开奖已更新，请重新计算。</p>}
    {report.pending > 0 && <p className="calculator-pending" role="status">{(report.pending * times).toLocaleString('zh-CN')} 注的官方奖额待公布。</p>}
    {!!report.grades.length && <ul className="calculator-grades" aria-label="各奖级奖金">
      {report.grades.map(grade => <li key={grade.label}>
        <strong>{grade.label}</strong><span>{(grade.count * times).toLocaleString('zh-CN')} 注 · {grade.pending === grade.count ? '待公布' : money(grade.known)}{grade.pending > 0 && grade.pending < grade.count && '，另 ' + grade.pending * times + ' 注待公布'}</span>
      </li>)}
    </ul>}
    <details className="calculator-result-detail" open={report.count === 1 || report.wins > 0}>
      <summary>查看逐组明细<ChevronDown size={15} /></summary>
      {detail}
    </details>
    <p className="calculator-fine-print">根据第 {report.draw.revision} 版开奖数据核算，活动派奖与实际兑付以官方公告为准。</p>
  </section>
}
