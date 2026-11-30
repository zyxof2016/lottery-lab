import { useEffect, useRef, useState, type FormEvent } from 'react'
import { BookOpen, Calculator, ChevronLeft, ChevronRight, ExternalLink } from 'lucide-react'
import { PageIntro, type Navigate } from './pages'
import { api, Balls, Empty, FormSelect, formOptions, games, money, PanelHeading, PlaySelect, useRemote } from './shared'
import type { Draw, Form, Game, GameOverview, Outcome, Ticket } from './types'

type EntryField = { label: string; min: number; max: number; fixedMin: number; fixedMax: number; repeatFixed: boolean; totalMin: number; totalMax: number }
type Setup = {
  schema: { label: string; kind: string; unitCost: number; fields: EntryField[] }
  guide: { summary: string; note: string | null; source: string; tiers: { label: string; condition: string }[] }
  draw: Draw | null
}
type Calculation = {
  draw: Draw; count: number; cost: number; wins: number; totalPrize: number | null; knownPrize: number; pending: number
  grades: { label: string; count: number; known: number; pending: number }[]
  rows: { ticket: Ticket; outcome: Outcome }[]
}
type EntryText = { fixed: string; pool: string }

const pageSize = 20
const blank = { fixed: '', pool: '' }
const quantity = (min: number, max: number) => min === max ? min + ' 个' : min + '–' + max + ' 个'

function parseNumbers(value: string, field: EntryField, label: string) {
  const parts = value.normalize('NFKC').split(/[\s,、;]+/u).filter(Boolean)
  if (parts.some(part => !/^\d{1,10}$/.test(part))) throw new Error(label + '请填写数字，多个号码用空格或逗号分隔。')
  const values = (field.max === 9 ? parts.flatMap(part => [...part]) : parts).map(Number)
  if (values.some(number => number < field.min || number > field.max)) {
    throw new Error(label + '号码须在 ' + field.min + '–' + field.max + ' 之间。')
  }
  return values
}

export function CalculatorPage({ game, issue: requestedIssue, overview, version, navigate }: {
  game: Game; issue?: string; overview?: GameOverview; version: string; navigate: Navigate
}) {
  const [play, setPlay] = useState(games[game].defaultPlay)
  const [form, setForm] = useState<Form>('single')
  const [selection, setSelection] = useState(requestedIssue || '')
  const [inputs, setInputs] = useState<EntryText[]>([])
  const [report, setReport] = useState<Calculation>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const request = useRef<AbortController>(null)
  useEffect(() => () => request.current?.abort(), [])

  const recent = useRemote<Draw[]>('/api/draws?game=' + game + '&limit=120', version)
  const issue = selection || recent.data?.[0]?.issue || ''
  const params = new URLSearchParams({ game, play, form, ...(issue ? { issue } : {}) })
  const setup = useRemote<Setup>('/api/calculator?' + params.toString(), version)
  const { schema, guide, draw } = setup.data || {}
  const grouped = play === 'group3' || play === 'group6'
  const bankers = schema?.fields.some(field => field.fixedMax > 0)
  const currentReport = report && draw?.revision === report.draw.revision && issue === report.draw.issue
  const guideHeading = useRef<HTMLHeadingElement>(null)

  function clearResult() {
    request.current?.abort()
    request.current = null
    setBusy(false)
    setReport(undefined)
    setError('')
  }

  function changeEntry(index: number, field: keyof EntryText, value: string) {
    clearResult()
    setInputs(current => {
      const next = [...current]
      next[index] = { ...(next[index] || blank), [field]: value }
      return next
    })
  }

  async function onSubmit(event: FormEvent) {
    event.preventDefault()
    if (!schema || !issue || busy) return
    clearResult()
    const controller = new AbortController()
    request.current = controller
    try {
      const groups = schema.fields.map((field, i) => ({
        fixed: parseNumbers(inputs[i]?.fixed || '', field, field.label + '胆码'),
        pool: parseNumbers(inputs[i]?.pool || '', field, field.label + (field.fixedMax ? '拖码' : '')),
      }))
      setBusy(true)
      const result = await api<Calculation>('/api/calculator', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ game, play, form, issue, groups }),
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

  function showGuide() {
    guideHeading.current?.focus({ preventScroll: true })
    guideHeading.current?.scrollIntoView({ block: 'start' })
  }

  return <>
    <PageIntro title="算奖工具" description="输入票面号码，按指定期次的官方开奖逐注核对。" game={game} navigate={navigate} page="calculator" />
    <div className="calculator-layout">
      <section className="panel calculator-entry">
        <PanelHeading title="填写彩票" action={guide && <button type="button" className="text-button calculator-guide-jump" onClick={showGuide}><BookOpen size={15} />查看玩法</button>} />
        <div className="calculator-controls control-strip">
          <label><span>开奖期次</span><select aria-label="开奖期次" value={issue} onChange={event => { clearResult(); setSelection(event.target.value) }} disabled={!recent.data?.length}>
            {!issue && <option value="">{recent.loading ? '加载开奖中' : '暂无已开奖期次'}</option>}
            {issue && !recent.data?.some(item => item.issue === issue) && <option value={issue}>第 {issue} 期</option>}
            {recent.data?.map(item => <option key={item.issue} value={item.issue}>第 {item.issue} 期 · {item.date}</option>)}
          </select></label>
          <PlaySelect game={game} options={overview?.plays} value={play} onChange={value => {
            clearResult()
            setInputs([])
            setPlay(value)
            setForm('single')
          }} />
          <FormSelect forms={formOptions(overview, play)} value={form} onChange={value => {
            clearResult()
            setInputs([])
            setForm(value)
          }} />
        </div>
        {draw && <div className="calculator-draw">
          <div><strong>开奖号码</strong><a className="text-button" href={draw.source} target="_blank" rel="noreferrer">官方公告 <ExternalLink size={13} /></a></div>
          <Balls game={game} ticket={draw} size="small" />
        </div>}
        {(setup.error || recent.error) && <div className="inline-alert calculator-message" role="alert">{setup.error || recent.error}</div>}
        {schema ? <form className="calculator-form" onSubmit={onSubmit}>
          <p className="calculator-instruction">{bankers ? '每注都包含胆码，拖码补足其余号码。' : schema.kind === 'positions' && form !== 'single' ? '在需要复式的位置填多个数字。' : '按票面填写号码。'}多个号码用空格或逗号分隔。</p>
          <div className={schema.kind === 'positions' ? 'calculator-fields positions' : 'calculator-fields'}>
            {schema.fields.map((field, index) => {
              const hintId = 'calculator-field-' + index
              const fixedLabel = field.label + '胆码'
              const poolLabel = field.label + (field.fixedMax ? '拖码' : '')
              const example = play === 'group3' && form === 'single' ? '1 1 2' :
                Array.from({ length: field.totalMin }, (_, i) => field.min + i).join(' ')
              return <div className="calculator-field" key={field.label}>
                {!!field.fixedMax && <label>
                  <span>{fixedLabel}</span>
                  <input type="text" aria-describedby={hintId} autoComplete="off" spellCheck={false} maxLength={16}
                    placeholder={'填 ' + quantity(field.fixedMin, field.fixedMax)} required value={inputs[index]?.fixed || ''}
                    onChange={event => changeEntry(index, 'fixed', event.target.value)} />
                </label>}
                <label><span>{poolLabel}</span>
                  <input type="text" aria-describedby={hintId} autoComplete="off" spellCheck={false} maxLength={400}
                    inputMode={field.totalMax === 1 ? 'numeric' : 'text'} placeholder={field.fixedMax ? '填拖码' : '如 ' + example}
                    required value={inputs[index]?.pool || ''} onChange={event => changeEntry(index, 'pool', event.target.value)} />
                </label>
                <small id={hintId}>{field.min}–{field.max} 范围内，{field.fixedMax ? '合计 ' : '填写 '}{quantity(field.totalMin, field.totalMax)}
                  {field.repeatFixed && '，可填相同的两个胆码'}</small>
              </div>
            })}
          </div>
          {error && <div className="inline-alert" role="alert">{error}</div>}
          <div className="calculator-submit">
            <button className="primary" type="submit" disabled={!draw || busy}><Calculator size={17} />{busy ? '正在核算' : '计算奖金'}</button>
            <span>{schema.label} · 每注 {money(schema.unitCost)}</span>
          </div>
        </form> : setup.loading && <Empty title="正在加载玩法" loading />}
      </section>

      {currentReport && <ResultPanel report={report} game={game} grouped={grouped} />}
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

function ResultPanel({ report, game, grouped }: { report: Calculation; game: Game; grouped: boolean }) {
  const [page, setPage] = useState(0)
  const [winsOnly, setWinsOnly] = useState(false)
  const rows = report.rows.map((row, index) => ({ ...row, index })).filter(row => !winsOnly || row.outcome.grade != null)
  const pages = Math.ceil(rows.length / pageSize)
  return <section className="panel calculator-result" aria-label="算奖结果">
    <PanelHeading title="算奖结果" meta={'第 ' + report.draw.issue + ' 期 · 开奖修订 ' + report.draw.revision} />
    <dl className="calculator-metrics" aria-live="polite">
      <div><dt>展开注数</dt><dd>{report.count.toLocaleString('zh-CN')} 注</dd></div>
      <div><dt>票面金额</dt><dd>{money(report.cost)}</dd></div>
      <div><dt>中奖注数</dt><dd>{report.wins.toLocaleString('zh-CN')} 注</dd></div>
      <div><dt>{report.pending ? '已核算奖金' : '税前奖金'}</dt><dd>{money(report.totalPrize ?? report.knownPrize)}</dd></div>
    </dl>
    {report.pending > 0 && <p className="calculator-pending" role="status">另有 {report.pending} 注中奖，官方单注奖额待公布。</p>}
    {!!report.grades.length && <ul className="calculator-grades" aria-label="各奖级奖金">
      {report.grades.map(grade => <li key={grade.label}><strong>{grade.label}</strong><span>{grade.count} 注 · {grade.pending === grade.count ? '待公布' : money(grade.known)}{grade.pending > 0 && grade.pending < grade.count && '，另 ' + grade.pending + ' 注待公布'}</span></li>)}
    </ul>}
    <div className="calculator-results-heading"><h3>逐注明细</h3>
      {report.wins > 0 && report.wins < report.count && <label><input type="checkbox" checked={winsOnly} onChange={event => { setWinsOnly(event.target.checked); setPage(0) }} />只看中奖</label>}
    </div>
    <ol className="calculator-rows">
      {rows.slice(page * pageSize, (page + 1) * pageSize).map(({ ticket, outcome, index }) => <li key={index}>
        <span className="ticket-index">第 {index + 1} 注</span>
        <Balls game={game} ticket={ticket} grouped={grouped} winning={report.draw} size="small" />
        <span className={'ticket-outcome' + (outcome.grade ? ' won' : '')}>{outcome.grade ? outcome.grade + ' · ' + money(outcome.prize) : '未中奖'}</span>
      </li>)}
    </ol>
    {pages > 1 && <div className="panel-tail split calculator-pagination">
      <button className="secondary" type="button" disabled={!page} onClick={() => setPage(value => value - 1)}><ChevronLeft size={15} />上一页</button>
      <span aria-live="polite">{page + 1} / {pages}</span>
      <button className="secondary" type="button" disabled={page + 1 >= pages} onClick={() => setPage(value => value + 1)}>下一页<ChevronRight size={15} /></button>
    </div>}
    <p className="calculator-fine-print">按官方奖级核算，活动派奖与实际兑付以官方公告为准。</p>
  </section>
}
