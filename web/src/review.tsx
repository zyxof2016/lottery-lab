import { useEffect, useRef, useState } from 'react'
import { Archive, ChevronDown, Download, FlaskConical, Info, LockKeyhole } from 'lucide-react'
import { PageIntro, TicketRows, type Navigate } from './pages'
import type { PlanPurchase } from './ledger-entry'
import { DiagnosisPanel, PlanEvidence } from './plan-evidence'
import { selectAlternative, TierPanel, TierReview } from './tiers'
import { TrialComparison } from './banker-trial'
import { ReplayValidationPanel } from './replay-validation'
import { api, Balls, BudgetSelect, dateLabel, Empty, filterSearch, formOptions, FormSelect, fullTime, games, kl8PoolName, money, PanelHeading, PlaySelect, roleLabels, roles, singleForm, Status, StructureSummary, useRemote } from './shared'
import type { ArchiveDetail, ArchiveOption, ArchiveRow, BudgetOption, Comparison, ComparisonValue, Draw, Form, Game, GameOverview, Plan, PlanResult, ReplayDetail, Role } from './types'

type Props = { game: Game; overview?: GameOverview; version: string; navigate: Navigate }
const archiveTypes = [
  { label: '单式冻结', fits: (form: Form) => form === 'single' },
  { label: '复式冻结', fits: (form: Form) => form.startsWith('multiple') },
  { label: '胆拖冻结', fits: (form: Form) => form.startsWith('dantuo') },
]

function FrozenBudgetList({ plans, selectedCost, onChange }: {
  plans: ArchiveOption[]; selectedCost: number; onChange: (cost: number) => void
}) {
  const [opened, setOpened] = useState(() => !window.matchMedia('(max-width: 760px)').matches)
  const showLimits = plans.some(plan => plan.budgetLimits?.length)
  return <details className="ranking archive-budgets" open={opened} onToggle={event => setOpened(event.currentTarget.open)}>
    <summary>本期冻结预算 · {plans.length} 档 <ChevronDown size={15} /></summary>
    <div className="table-wrap"><table aria-label="本期冻结预算">
      <thead><tr>{showLimits && <th scope="col">预算上限</th>}<th scope="col">实际成本 / 注数</th><th scope="col">原号码规格</th></tr></thead>
      <tbody>{plans.map(plan => <tr key={plan.cost} className={plan.cost === selectedCost ? 'selected' : undefined}>
        {showLimits && <td>{plan.budgetLimits?.length ? plan.budgetLimits.map(money).join(' / ') : '—'}</td>}
        <td><button type="button" className="text-button" aria-pressed={plan.cost === selectedCost}
          onClick={() => onChange(plan.cost)}>{money(plan.cost)} · {plan.ticketCount} 注</button></td>
        <td>{plan.zoneLabel}</td>
      </tr>)}</tbody>
    </table></div>
  </details>
}

function ReviewedTickets({ game, plan, result, winning }: { game: Game; plan: Plan; result?: PlanResult; winning?: Draw | null }) {
  const [limit, setLimit] = useState(20)
  const [bestOnly, setBestOnly] = useState(false)
  const best = game === 'kl8' && plan.structure && result
    ? result.outcomes.flatMap((outcome, i) => outcome.main === result.bestMain ? [i] : [])
    : undefined
  const indices = bestOnly ? best : undefined
  const count = indices?.length ?? plan.tickets.length
  return <>
    {best && result && <div className="archive-setting">
      <label className="trend-checkbox"><input type="checkbox" checked={bestOnly}
        onChange={event => { setBestOnly(event.target.checked); setLimit(20) }} />只看命中最多的单注</label>
      <span className="hint">最高命中 {result.bestMain} 个，共 {best.length} 注</span>
    </div>}
    <TicketRows game={game} plan={plan} result={result} winning={winning} limit={limit} indices={indices} />
    {count > limit && <div className="panel-tail centered">
      <button type="button" className="secondary" onClick={() => setLimit(limit + 20)}>再显示 {Math.min(20, count - limit)} 注 · 共 {count} 注</button>
    </div>}
  </>
}

export function ArchivesPage({ game, overview, version, issue, search, navigate, notice, onPurchase }: Props & {
  issue?: string; search: string; notice: (text: string) => void; onPurchase: (selection: PlanPurchase) => void
}) {
  const rows = useRemote<ArchiveRow[]>('/api/archives?game=' + game, version)
  const latestIssue = rows.data?.[0]?.issue
  const [initialIssue, setInitialIssue] = useState(latestIssue)
  useEffect(() => {
    if (!issue && latestIssue) setInitialIssue(current => current ?? latestIssue)
  }, [issue, latestIssue])
  const selected = issue ?? initialIssue ?? latestIssue
  const issueList = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const list = issueList.current
    const active = list?.querySelector<HTMLElement>('.selected')
    if (list && active && list.scrollWidth > list.clientWidth) {
      list.scrollLeft = active.offsetLeft - (list.clientWidth - active.offsetWidth) / 2
    }
  }, [selected, rows.data?.length])
  const params = new URLSearchParams(search)
  const requestedCost = Number(params.get('cost')) || undefined
  const filters = new URLSearchParams({ compact: 'true' })
  for (const name of ['play', 'form', 'role', 'cost']) {
    const value = params.get(name)
    if (value) filters.set(name, value)
  }
  const path = '/api/archives/' + game + '/' + selected
  const record = useRemote<ArchiveDetail & { options: ArchiveOption[] }>(
    selected ? path + '?' + filters : null, version, { keepFilters: true, cacheSize: 8 })
  const detail = record.data
  const capture = detail?.archive.capture
  const original = capture?.plans[0]
  const retained = params.get('retain') !== '0'
  const alternate = selectAlternative(original, retained)
  const plan = alternate ? original?.retention?.alternative : original
  const result = alternate ? detail?.results[0]?.retention?.alternative : detail?.results[0]
  const explanation = detail?.explanations?.[0]
  const play = plan?.play || games[game].defaultPlay
  const form = plan?.form || 'single'
  const options = detail?.options || []
  const archivedPlays = overview?.plays.filter(option => options.some(item => item.play === option.id))
  const forms = options.filter(item => item.play === play && item.isDefault)
    .map(item => item.form === 'single' ? singleForm : { id: item.form, label: item.formLabel })
  const budgets = options.filter(item => item.play === play && item.form === form)
  const budget = budgets.find(item => item.cost === plan?.cost)
  const currentForm = formOptions(overview, play).find(item => item.id === form)
  const replayBudgets = useRemote<BudgetOption[]>(detail?.draw && form !== 'single' && currentForm && !currentForm.recommendationBlock
    ? '/api/archives/budgets?' + new URLSearchParams({ game, play, form }) : null)
  const [exporting, setExporting] = useState(false)

  function change(changes: Record<string, string | number | undefined>) {
    if (selected) navigate('archives', game, selected + filterSearch(search, { retain: undefined, ...changes }))
  }

  async function download() {
    if (!detail || exporting) return
    setExporting(true)
    try {
      const { archive, draw, results } = await api<ArchiveDetail>(path)
      const file = new Blob([JSON.stringify({ archive, draw, results }, null, 2)], { type: 'application/json' })
      const url = URL.createObjectURL(file)
      const link = document.createElement('a')
      link.href = url
      link.download = game + '-' + selected + '-archive.json'
      link.click()
      window.setTimeout(() => URL.revokeObjectURL(url), 1000)
      notice('完整档案已导出。')
    } catch {
      notice('完整档案下载失败，请重试。')
    } finally {
      setExporting(false)
    }
  }

  return <>
    <PageIntro title="留档记录" description="查看开奖前冻结的原方案、逐注结算与漏选依据。" game={game} navigate={navigate} page="archives" />
    {selected ? <div className="archive-layout">
      <section className="panel archive-list">
        <PanelHeading title="期次" meta={(rows.data?.length || 0) + ' 份档案'} action={<span className="feature-icon neutral"><Archive size={18} /></span>} />
        <div ref={issueList}>{rows.data?.map(row => <button type="button" key={row.issue} className={selected === row.issue ? 'selected' : ''} aria-pressed={selected === row.issue} onClick={() => navigate('archives', game, row.issue + (search ? '?' + search : ''))}>
          <span><strong>第 {row.issue} 期</strong><small>{dateLabel(row.date)} · {row.settled ? '已结算' : row.excluded ? '已排除' : row.revision ? '待奖额公布' : '等待开奖'}</small></span>
        </button>)}</div>
      </section>
      {detail && capture && original && plan ? <div className="archive-detail" aria-busy={record.loading}>
        <section className="panel full-plan">
          <PanelHeading title={'第 ' + capture.issue.issue + ' 期'} meta={<>冻结于 {fullTime(capture.frozenAt)}<span className="archive-input"> · 第 {capture.inputIssue} 期数据截止</span></>}
            action={<button type="button" className="secondary" disabled={exporting} onClick={download}><Download size={16} />{exporting ? '正在导出' : '导出档案'}</button>} />
          <div className="archive-setting">
            <div className="segmented" role="group" aria-label="冻结档案类型">{archiveTypes.map(type => {
              const available = forms.filter(option => type.fits(option.id))
              const target = available.find(option => option.id === 'multiple_both') || available[0]
              if (!target) return null
              const active = type.fits(form)
              return <button type="button" key={type.label} className={active ? 'active' : ''} aria-pressed={active} onClick={() => {
                if (!active) change({ form: target.id, cost: undefined })
              }}>{type.label}</button>
            })}</div>
          </div>
          <div className="archive-setting archive-filters">
            <PlaySelect game={game} options={archivedPlays} value={play} onChange={value => change({ play: value, cost: undefined })} />
            <FormSelect forms={forms} value={form} onChange={value => change({ form: value, cost: undefined })} />
            {form !== 'single' && budget && <BudgetSelect budgets={budgets} budget={budget} onChange={cost => change({ cost })} />}
            <label><span>策略</span><select value={plan.role} aria-label="档案策略" onChange={event => change({ role: event.target.value })}>{roles.map(value => <option key={value} value={value}>{roleLabels[value]}</option>)}</select></label>
          </div>
          {form !== 'single' && requestedCost != null && requestedCost !== budget?.cost && <p className="hint">本期没有 {money(requestedCost)} 成本档，已显示默认档。</p>}
          {form.startsWith('multiple') && budget && <FrozenBudgetList plans={budgets} selectedCost={budget.cost} onChange={cost => change({ cost })} />}
          {detail.draw && <div className="archive-draw">
            <div><small>开奖号码 · 修订 {detail.draw.revision}</small><a className="text-button" href={detail.draw.source} target="_blank" rel="noreferrer">官方公告</a></div>
            <Balls game={game} ticket={detail.draw} />
          </div>}
          <div className="plan-summary">
            <Status type={!result ? (detail.draw ? 'excluded' : 'frozen') : result.prize != null ? 'settled' : 'prizes'} /><div><strong>{[plan.name, plan.presetLabel].filter(Boolean).join(' · ')}</strong><span>{plan.reasons[0]}</span></div>
            <div className="plan-cost"><strong>{money(plan.cost)}</strong><span>模拟成本 · {plan.tickets.length} 注</span>
              {result && <><strong>{money(result.prize)}</strong><span>模拟奖金</span></>}</div>
          </div>
          <TierPanel game={game} tier={detail.tier} original={original} retained={retained} result={result}
            onChange={value => change({ retain: value ? undefined : 0 })} />
          {plan.structure && <StructureSummary bundle={plan} structure={plan.structure} game={game} winning={detail.draw ?? undefined} />}
          <ReviewedTickets key={[selected, play, form, plan.cost, plan.role, plan.version].join('/')} game={game} plan={plan} result={result} winning={detail.draw} />
          <div className="panel-tail">
            <button type="button" className="secondary" disabled={record.loading} onClick={() => onPurchase({
              plan, issue: capture.issue, playLabel: archivedPlays && archivedPlays.length > 1 ? archivedPlays.find(item => item.id === play)?.label : undefined,
            })}>记为已购</button>
            {detail.draw && replayBudgets.data?.some(item => item.cost === plan.cost) &&
              <button type="button" className="text-button" disabled={record.loading} onClick={() => navigate('review', game,
                '?' + new URLSearchParams({ play, form, cost: String(plan.cost), historical: 'true', limit: '50',
                  issue: capture.issue.issue }))}>按当前策略回放本期</button>}
          </div>
          <div className="hint hash"><LockKeyhole size={14} />档案摘要 <code>{detail.archive.digest}</code></div>
        </section>
        {result ? <DiagnosisPanel game={game} plan={plan} result={result} diagnoses={explanation?.diagnoses} guide={detail.guides?.[play]} />
          : <section className="panel"><Empty title={detail.draw ? '档案已排除' : '等待开奖'}>
            {detail.draw && '官方开奖日期对应的截止时间早于档案冻结时间。'}
          </Empty></section>}
        <PlanEvidence game={game} plan={plan} inputIssue={capture.inputIssue} fallbackOrder={explanation?.selectionOrder} />
      </div> : <section className="panel"><Empty title="暂无期次档案" loading={record.loading} error={record.error} /></section>}
    </div> : <section className="panel">
      <Empty title="还没有冻结档案" loading={rows.loading} error={rows.error}>
        {overview?.next ? '第 ' + overview.next.issue + ' 期计划于 ' + fullTime(overview.next.freezeAt) + ' 自动留档。' : '同步官方开奖后会安排下一期。'}
      </Empty>
      <div className="panel-tail centered"><button type="button" className="secondary" onClick={() => navigate('plan', game)}>查看本期方案</button></div>
    </section>}
  </>
}

export function ReviewPage({ game, overview, version, navigate, search }: Props & { search: string }) {
  const params = new URLSearchParams(search)
  const play = overview?.plays.find(item => item.id === params.get('play'))?.id ?? games[game].defaultPlay
  const preferredForm = params.get('form') || 'single'
  const preferredCost = Number(params.get('cost')) || undefined
  const replayIssue = params.get('issue') || undefined
  function setReplayIssue(issue?: string) {
    navigate('review', game, filterSearch(search, { issue, cost: budget?.cost }))
  }
  const [winsOnly, setWinsOnly] = useState(false)
  const [missedRole, setMissedRole] = useState<Role | ''>('')
  const archiveCount = overview?.archiveCount
  const [initialHistory, setInitialHistory] = useState<boolean>()
  useEffect(() => {
    if (archiveCount !== undefined) setInitialHistory(current => current ?? (archiveCount === 0))
  }, [archiveCount])
  const historical = params.has('historical') ? params.get('historical') === 'true' : initialHistory ?? (archiveCount === 0)
  const limits = [7, 10, 20, 30, 40, 50]
  const limit = limits.find(n => n === Number(params.get('limit'))) ?? (historical ? 50 : 20)
  function change(changes: Record<string, string | number | undefined>) {
    setWinsOnly(false)
    setMissedRole('')
    navigate('review', game, filterSearch(search, { issue: undefined, historical: String(historical), ...changes }))
  }
  const forms = formOptions(overview, play)
  const form = forms.find(item => item.id === preferredForm)?.id || 'single'
  const filters = new URLSearchParams({ game, play, form })
  const loadingScope = !overview
  const archivedBudgets = !historical
  const blocked = forms.find(item => item.id === form)?.recommendationBlock
  const budgets = useRemote<BudgetOption[]>(form !== 'single' && !(historical && blocked) ? '/api/archives/budgets?' + filters + (archivedBudgets ? '&archived=true' : '') : null, archivedBudgets ? version : undefined)
  const preferredBudget = budgets.data?.find(item => item.cost === preferredCost)
  const budget = preferredBudget ?? budgets.data?.find(item => item.isDefault) ?? budgets.data?.[0]
  const query = new URLSearchParams(filters)
  query.set('historical', String(historical))
  query.set('limit', String(limit))
  if (budget) query.set('cost', String(budget.cost))
  const comparison = useRemote<Comparison>(!loadingScope && (form === 'single' || budget) ? '/api/compare?' + query : null, version)
  const result = comparison.data
  const rows = result?.rows ?? []
  const winningRows = rows.filter(row => row.results.some(item => item.wins > 0 || item.retention?.alternative?.wins))
  const hasBankers = rows.some(row => row.results.some(item => item.bankers))
  const visibleRows = hasBankers && missedRole
    ? rows.filter(row => row.results.some(item =>
      item.role === missedRole && item.bankers?.hits === 0 && (!winsOnly || item.wins > 0)))
    : winsOnly ? winningRows : rows
  const showCoverage = game === 'kl8' && form !== 'single'
  const zeroPrize = game === 'kl8' && Number(play.slice(4)) >= 7
  const loading = loadingScope || budgets.loading || comparison.loading
  const error = budgets.error || comparison.error || (form !== 'single' && budgets.data && !budget ? '当前票型没有此成本档。' : null)

  function archiveTarget(issue: string) {
    const search = new URLSearchParams({ play, form })
    if (budget) search.set('cost', String(budget.cost))
    if (params.get('retain') === '0') search.set('retain', '0')
    return issue + '?' + search
  }

  return <>
    <PageIntro title="策略复盘" description="按同一期次、玩法、票型和成本比较主策略、实验策略和随机对照。" game={game} navigate={navigate} page="review" />
    <div className="panel control-strip review-filters">
      <div><span>复盘类型</span><div className="segmented">
        <button type="button" aria-pressed={!historical} className={historical ? '' : 'active'} onClick={() => change({ historical: 'false' })}>留档实绩</button>
        <button type="button" aria-pressed={historical} className={historical ? 'active' : ''} onClick={() => change({ historical: 'true' })}>历史回放</button>
      </div></div>
      <PlaySelect game={game} options={overview?.plays} value={play} onChange={value => change({ play: value, cost: undefined })} />
      <FormSelect recommendations={historical} forms={forms} value={form} onChange={value => change({ form: value, cost: undefined })} />
      {budget && budgets.data && <BudgetSelect budgets={budgets.data} budget={budget} onChange={cost => change({ cost })} />}
      <label><span>期次范围</span><select aria-label="期次范围" value={limit} onChange={event => change({ limit: event.target.value })}>{limits.map(n => <option value={n} key={n}>最近 {n} 期</option>)}</select></label>
    </div>
    {form !== 'single' && preferredCost != null && budget && !preferredBudget && <p className="hint">当前复盘范围没有 {money(preferredCost)} 成本档，已显示可用档。</p>}
    {historical && blocked ? <section className="panel"><Empty title="该玩法不提供胆拖回放">{blocked} 已冻结的方案可在「留档实绩」中查看。</Empty></section> :
    result && result.rows.length > 0 ? <>
      {historical && replayIssue && !result.rows.some(row => row.issue === replayIssue) &&
        <p className="hint">第 {replayIssue} 期不在可回放范围内，请查看冻结档案。</p>}
      {hasBankers && <TrialComparison rows={rows} zeroPrize={zeroPrize} />}
      {showCoverage && <Kl8StrategyReview rows={rows} />}
      <TierReview comparison={result} showPositive={zeroPrize} />
      {historical && result.validation && <ReplayValidationPanel validation={result.validation} />}
      <section className="panel comparison-summary">
        <PanelHeading title={historical ? '逐期票组汇总' : '真实留档对照'} meta={'共同期次 ' + result.rows.length + ' 期 · 奖额完整 ' + result.qualified + ' 期 · 每套每期 ' + money(result.rows[0].results[0].cost) + ' / ' + result.rows[0].results[0].ticketCount + ' 注'}
          action={<span className="feature-icon"><FlaskConical size={20} /></span>} />
        {result.metrics.length > 0 ? <div className="compare-grid">{result.metrics.map(metric => <article className="metric-card" key={metric.role}>
          <div className="metric-role"><i className={metric.role} />{roleLabels[metric.role]}</div><h3>{money(metric.prize - metric.cost)}</h3>
          <span>累计模拟净额 · {metric.winIssues}/{metric.draws} 期见奖</span>
          <dl><div><dt>成本</dt><dd>{money(metric.cost)}</dd></div><div><dt>奖金</dt><dd>{money(metric.prize)}</dd></div>
            <div><dt>回本期数</dt><dd>{metric.breakEvenIssues}/{metric.draws}</dd></div>
            {showCoverage && <CoverageStats rows={rows} role={metric.role} reference={budget?.expectedBestMain} />}
            {zeroPrize && <div><dt>有正向命中奖的期数</dt><dd>{metric.positiveWinIssues}/{metric.draws}</dd></div>}
            {metric.bankers && <>
              <div><dt>胆码命中率</dt><dd>{metric.bankers.hits}/{metric.bankers.total} 个 · {(metric.bankers.hits * 100 / metric.bankers.total).toFixed(2)}%</dd></div>
              <div><dt>胆码全中</dt><dd>{metric.bankers.allHit}/{metric.bankers.draws} 期</dd></div>
              <div><dt>胆码全未中</dt><dd>{metric.bankers.missed}/{metric.bankers.draws} 期</dd></div>
              {metric.bankers.missed > 0 && <>
                <div><dt>{zeroPrize ? '其中有正向命中奖' : '其中见奖'}</dt><dd>{metric.bankers.positiveWins} 期</dd></div>
                {zeroPrize && <div><dt>其中仅中零命奖</dt><dd>{metric.bankers.zeroOnlyWins} 期</dd></div>}
                <div><dt>其中回本</dt><dd>{metric.bankers.breakEven} 期</dd></div>
              </>}
            </>}
            {metric.largestPeriodPrize && <div><dt>单期最高奖金 · {metric.largestPeriodPrize.issue}</dt><dd>{money(metric.largestPeriodPrize.prize)}</dd></div>}
            {metric.largestTicketPrize && <div><dt>单注最高奖金 · {metric.largestTicketPrize.issue}</dt><dd>{money(metric.largestTicketPrize.prize)}</dd></div>}
            {!historical && metric.pairedMeanDelta != null && <div><dt>每期较随机净额差</dt><dd>{money(metric.pairedMeanDelta)}</dd></div>}
            {!historical && metric.pairedInterval && <div><dt>近似 95% 区间</dt><dd>{money(metric.pairedInterval[0])} 至 {money(metric.pairedInterval[1])}</dd></div>}
          </dl><details className="version-note"><summary>查看策略版本</summary><small>{metric.version}</small></details>
        </article>)}</div> : <div className="hint"><Info size={16} />{result.mixedVersions ? '存在多个策略版本，请按下方逐期查看。' : '暂时没有三个方案的奖额均已公布的期次。'}</div>}
        <div className="hint"><Info size={16} /><span>{historical ? '每期只使用该期之前的开奖数据生成方案。此处及下方逐期表展示固定一组随机票。' : '这里只统计开奖前实际冻结的票组。'} {form === 'single' ? '每组票采用相同注数。' : '各组按完整展开注数计算成本，同期成本相同。'} {budget?.poolSize != null && '本档号码池共 ' + budget.poolSize + ' 个号码。'} {showCoverage && '每期取命中最多的一注。若整票覆盖的开奖号多于该注命中数，计为命中分散在多注。'} {zeroPrize && '见奖率含零命奖。'} {hasBankers && '胆码命中率按累计命中个数除以累计胆码个数计算。'}{hasBankers && game === 'qlc' && '七乐彩特别号计入命中。'}</span></div>
      </section>
      <section className="panel data-panel">
        <PanelHeading title="逐期对照" meta={'任一策略见奖 ' + winningRows.length + ' / ' + result.rows.length + ' 期'}
          action={<label className="trend-checkbox"><input type="checkbox" checked={winsOnly}
            onChange={event => { setWinsOnly(event.target.checked); setReplayIssue(undefined) }} />{hasBankers && missedRole ? '只看该策略见奖期' : '只看见奖期'}</label>} />
        {hasBankers && <div className="archive-setting">
          <label><span>胆码命中筛选</span><select aria-label="胆码命中筛选" value={missedRole} onChange={event => {
            setMissedRole(event.target.value as Role | '')
            setReplayIssue(undefined)
          }}>
            <option value="">全部期次</option>
            {roles.map(role => <option key={role} value={role}>{roleLabels[role]}胆码全未中</option>)}
          </select></label>
          <span className="hint">显示 {visibleRows.length} 期，筛选仅影响逐期对照。{game === 'qlc' && '特别号码计入胆码命中。'}</span>
        </div>}
        <div className="table-wrap issue-comparison"><table className="comparison-table"><thead><tr><th>期号 / 日期</th>{roles.map(role => <th key={role}>{roleLabels[role]}净额</th>)}<th>{historical ? '明细' : '档案'}</th></tr></thead><tbody>{
          [...visibleRows].reverse().map(row => <tr key={row.issue}>
            <td><strong>{row.issue}</strong><small>{row.date}</small></td>
            {roles.map(role => <OutcomeCell key={role} game={game} showCoverage={showCoverage} value={row.results.find(item => item.role === role)} />)}
            <td>{historical ? <button type="button" className="text-button" aria-expanded={replayIssue === row.issue}
              aria-label={'查看第 ' + row.issue + ' 期回放明细'} onClick={() => setReplayIssue(row.issue)}>查看明细</button> :
              <button type="button" className="text-button" onClick={() => navigate('archives', game, archiveTarget(row.issue))}>查看档案</button>}</td>
          </tr>)
        }</tbody></table></div>
        {!visibleRows.length && <p className="hint">当前范围内没有符合筛选条件的期次。</p>}
      </section>
      {historical && replayIssue && (!preferredCost || preferredBudget) && result.rows.some(row => row.issue === replayIssue) &&
        <ReplayInspection key={game + '/' + replayIssue} game={game} issue={replayIssue} play={play} form={form} budget={budget} limit={limit} version={version}
          close={() => setReplayIssue(undefined)} />}
    </> : <section className="panel">
      <Empty title={historical ? '没有足够的历史开奖样本' : '当前成本档暂无已开奖的留档'} loading={loading} error={error}>
        {historical ? '至少需要 11 期官方数据，前 10 期用于预热。' : '本档在开奖前冻结后，开奖数据同步时会自动结算。可先查看同成本的历史回放。'}
      </Empty>
      {!historical && !blocked && !loading && !error && <div className="panel-tail centered"><button type="button" className="secondary" onClick={() => change({ historical: 'true' })}>查看历史回放</button></div>}
    </section>}
  </>
}

function Kl8StrategyReview({ rows }: { rows: Comparison['rows'] }) {
  // Both algorithms have been used in different roles. Match the full
  // version and cost of each role in the latest pair before summarizing.
  const latest = rows[rows.length - 1].results
  const primaryName = kl8PoolName(latest[0].version)
  const challengerName = kl8PoolName(latest[1].version)
  if (!primaryName || !challengerName) return null
  const paired = rows.flatMap(row => {
    if (!latest.every((v, i) => row.results[i]?.role === v.role &&
      row.results[i].version === v.version && row.results[i].cost === v.cost)) return []
    const [primary, challenger, baseline] = row.results
    if (!primary || !challenger || !baseline || primary.cost !== challenger.cost || primary.cost !== baseline.cost) return []
    return [{ issue: row.issue, primary: primary.bestMain, challenger: challenger.bestMain, baseline: baseline.bestMain }]
  })
  if (!paired.length) return null
  const period = (label: string, values: typeof paired) => {
    const mean = (field: 'primary' | 'challenger' | 'baseline') =>
      (values.reduce((sum, row) => sum + row[field], 0) / values.length).toFixed(2)
    const more = values.filter(row => row.primary > row.challenger).length
    const less = values.filter(row => row.primary < row.challenger).length
    return <tr>
      <th scope="row">{label} · {values.length} 期<small>{values[0].issue} 至 {values[values.length - 1].issue}</small></th>
      <td>{mean('primary')}</td><td>{mean('challenger')}</td><td>{mean('baseline')}</td>
      <td>{more} / {values.length - more - less} / {less}</td>
    </tr>
  }
  const split = Math.floor(paired.length / 2)
  const excluded = rows.length - paired.length
  return <section className="panel comparison-summary" aria-label="单注最高命中对照">
    <PanelHeading title="单注最高命中对照" meta={'主策略 · ' + primaryName + '　实验策略 · ' + challengerName} />
    <div className="table-wrap" tabIndex={0} role="region" aria-label="主策略与实验策略命中对比">
      <table className="comparison-table validation-table experiment-table">
        <thead><tr><th>期次</th><th>主策略</th><th>实验</th><th>随机</th><th>主推多中 / 平 / 少中</th></tr></thead>
        <tbody>{period('全部', paired)}
          {split > 0 && <>{period('前段', paired.slice(0, split))}{period('后段', paired.slice(split))}</>}
        </tbody>
      </table>
    </div>
    <div className="hint"><Info size={16} /><span>每期取命中最多的一注，表中列出平均命中个数和主策略相对实验策略多中、持平、少中的期数。零命奖按命中 0 个计，随机对照每期取一组。
      {excluded > 0 && '另有 ' + excluded + ' 期的策略版本或成本不同，单独保留在明细中。'}短期领先无法预测下期结果。</span></div>
  </section>
}

function CoverageStats({ rows, role, reference }: { rows: Comparison['rows']; role: Role; reference?: number }) {
  const values = rows.filter(row => row.results.length === 3 && row.results.every(item => item.prize != null))
    .flatMap(row => row.results.filter(item => item.role === role))
  if (!values.length) return null
  const mean = (field: 'coveredMain' | 'bestMain') =>
    (values.reduce((sum, value) => sum + value[field], 0) / values.length).toFixed(2)
  return <>
    <div><dt>单注最高命中均值</dt><dd>{mean('bestMain')} 个</dd></div>
    {reference != null && <div><dt>同规格理论均值</dt><dd>{reference.toFixed(2)} 个</dd></div>}
    <div><dt>单注最高纪录</dt><dd>{Math.max(...values.map(value => value.bestMain))} 个</dd></div>
    <div><dt>期均覆盖开奖号</dt><dd>{mean('coveredMain')} / 20</dd></div>
    <div><dt>命中分散在多注</dt><dd>{values.filter(value => value.coveredMain > value.bestMain).length} / {values.length} 期</dd></div>
  </>
}

function OutcomeCell({ game, value, showCoverage }: { game: Game; value?: ComparisonValue; showCoverage: boolean }) {
  if (!value) return <td>—</td>
  const separate = ['ssq', 'dlt', 'qxc', 'qlc'].includes(game)
  const hits = separate ? value.bestMain + '＋' + value.bestExtra : value.bestMain + ' 个'
  return <td className={value.wins ? 'award-cell' : undefined}>
    {value.prize == null ? '待公布' : money(value.prize - value.cost)}
    {showCoverage && <small>单注最高 {value.bestMain} · 整票 {value.coveredMain}/20</small>}
    {value.wins > 0 ? <small>{value.wins} 注见奖</small> : !showCoverage && <small>单注最高 {hits}</small>}
    {value.bankers && <small>胆码 {value.bankers.hits}/{value.bankers.total}{value.wins > 0 && !value.positiveWins && ' · 仅零命奖'}</small>}
    {value.bankerTrial && <small>多轮 {value.bankerTrial.bankers.hits}/{value.bankerTrial.bankers.total} · {value.bankerTrial.changed ? '换胆' : '同胆'} · {value.bankerTrial.wins} 注见奖</small>}
    {value.retention?.alternative && <small className="retained-net">{value.retention.independentKept != null ? '独立对照' : '保留组合'} {value.retention.alternative.prize == null
      ? '待公布' : money(value.retention.alternative.prize - value.cost)}</small>}
  </td>
}

function ReplayInspection({ game, issue, play, form, budget, limit, version, close }: {
  game: Game; issue: string; play: string; form: Form; budget?: BudgetOption; limit: number; version: string; close: () => void
}) {
  const [role, setRole] = useState<Role>('primary')
  const anchor = useRef<HTMLElement>(null)
  const query = new URLSearchParams({ play, form, role, limit: String(limit) })
  if (budget) query.set('cost', String(budget.cost))
  const request = '/api/replay/' + game + '/' + issue + '?' + query
  const replay = useRemote<ReplayDetail>(request, version)
  const row = replay.data
  useEffect(() => {
    anchor.current?.focus({ preventScroll: true })
    anchor.current?.scrollIntoView({ block: 'start' })
  }, [])
  return <section ref={anchor} className="replay-inspection" aria-label={'第 ' + issue + ' 期回放明细'} tabIndex={-1}>
    <div className="panel">
      <PanelHeading title={'第 ' + issue + ' 期回放明细'} meta={row ? '开奖样本截止第 ' + row.inputIssue + ' 期 · ' + money(row.plan.cost) + ' / ' + row.plan.tickets.length + ' 注' : undefined}
        action={<button type="button" className="secondary" onClick={close}>关闭明细</button>} />
      <div className="archive-setting">
        <label><span>回放策略</span><select aria-label="回放策略" value={role} onChange={event => setRole(event.target.value as Role)}>
          {roles.map(value => <option key={value} value={value}>{roleLabels[value]}</option>)}
        </select></label>
      </div>
      {row && <div className="archive-draw"><div><small>实际开奖号码</small><Balls game={game} ticket={row.draw} /></div></div>}
      {row && <TierPanel game={game} tier={row.tier} original={row.plan} retained result={row.result} />}
    </div>
    {row ? <>
      <DiagnosisPanel game={game} plan={row.plan} result={row.result} guide={row.guide} />
      <section className="panel full-plan replay-tickets">
        <PanelHeading title="逐注核对" meta={row.plan.name} />
        {row.plan.structure && <StructureSummary game={game} structure={row.plan.structure} bundle={row.plan} winning={row.draw} />}
        <ReviewedTickets key={role + row.plan.version} game={game} plan={row.plan} result={row.result} winning={row.draw} />
      </section>
      <PlanEvidence game={game} plan={row.plan} inputIssue={row.inputIssue} />
    </> : <section className="panel"><Empty title="暂无回放明细" loading={replay.loading} error={replay.error} /></section>}
  </section>
}
