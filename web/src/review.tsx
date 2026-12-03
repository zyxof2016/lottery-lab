import { useEffect, useRef, useState } from 'react'
import { Archive, BarChart3, ChevronDown, Download, FlaskConical, Info, LockKeyhole } from 'lucide-react'
import { PageIntro, TicketRows, type Navigate } from './pages'
import type { PlanPurchase } from './ledger-entry'
import { DiagnosisPanel, PlanEvidence } from './plan-evidence'
import { ReplayValidationPanel } from './replay-validation'
import { Balls, BudgetSelect, dateLabel, Empty, formOptions, FormSelect, fullTime, games, money, PanelHeading, PlaySelect, roleLabels, roles, singleForm, Status, StructureSummary, useRemote } from './shared'
import type { ArchiveDetail, ArchiveRow, BudgetOption, Comparison, Draw, Form, Game, GameOverview, Plan, PlanResult, ReplayDetail, Role } from './types'

type Props = { game: Game; overview?: GameOverview; version: string; navigate: Navigate }
const archiveTypes = [
  { label: '单式冻结', fits: (form: Form) => form === 'single' },
  { label: '复式冻结', fits: (form: Form) => form.startsWith('multiple') },
  { label: '胆拖冻结', fits: (form: Form) => form.startsWith('dantuo') },
]

function FrozenBudgetList({ plans, selectedCost, onChange }: {
  plans: Plan[]; selectedCost: number; onChange: (cost: number) => void
}) {
  const [opened, setOpened] = useState(true)
  return <details className="ranking archive-budgets" open={opened} onToggle={event => setOpened(event.currentTarget.open)}>
    <summary>本期冻结预算 · {plans.length} 档 <ChevronDown size={15} /></summary>
    <div className="table-wrap"><table aria-label="本期冻结预算">
      <thead><tr><th scope="col">预算上限</th><th scope="col">实际成本 / 注数</th><th scope="col">原号码规格</th></tr></thead>
      <tbody>{plans.map(plan => <tr key={plan.cost} className={plan.cost === selectedCost ? 'selected' : undefined}>
        <td>{plan.budgetLimits?.length ? plan.budgetLimits.map(money).join(' / ') : '—'}</td>
        <td><button type="button" className="text-button" aria-pressed={plan.cost === selectedCost}
          onClick={() => onChange(plan.cost)}>{money(plan.cost)} · {plan.tickets.length} 注</button></td>
        <td>{plan.structure?.zones.map(zone => zone.label + ' ' + zone.pool.length + ' 个').join(' · ')}</td>
      </tr>)}</tbody>
    </table></div>
  </details>
}

function ReviewedTickets({ game, plan, result, winning }: { game: Game; plan: Plan; result?: PlanResult; winning?: Draw | null }) {
  const [limit, setLimit] = useState(20)
  return <>
    <TicketRows game={game} plan={plan} result={result} winning={winning} limit={limit} />
    {plan.tickets.length > limit && <div className="panel-tail centered">
      <button type="button" className="secondary" onClick={() => setLimit(limit + 20)}>再显示 {Math.min(20, plan.tickets.length - limit)} 注 · 共 {plan.tickets.length} 注</button>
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
  const record = useRemote<ArchiveDetail>(selected ? '/api/archives/' + game + '/' + selected : null, version)
  const params = new URLSearchParams(search)
  const [preferredPlay, setPlay] = useState(params.get('play') || games[game].defaultPlay)
  const [role, setRole] = useState<Role>(roles.find(value => value === params.get('role')) || 'primary')
  const [preferredForm, setForm] = useState((params.get('form') || 'single') as Form)
  const [preferredCost, setCost] = useState(Number(params.get('cost')) || undefined)
  const detail = record.data
  const capture = detail?.archive.capture
  const archivedPlays = overview?.plays.filter(option => capture?.plans.some(item => item.play === option.id))
  const play = capture?.plans.some(item => item.play === preferredPlay) ? preferredPlay : games[game].defaultPlay
  const forms = capture?.plans.filter(item => item.play === play && item.role === 'primary' && !item.extraBudget)
    .map(item => item.structure ? { id: item.form, label: item.structure.label } : singleForm) || [singleForm]
  const form = forms.some(item => item.id === preferredForm) ? preferredForm : 'single'
  const frozenPlans = capture?.plans.filter(item => item.play === play && (item.form || 'single') === form && item.role === 'primary') || []
  const budgets = frozenPlans.map(item => ({ cost: item.cost, ticketCount: item.tickets.length, isDefault: !item.extraBudget, budgetLimits: item.budgetLimits, presetLabel: item.presetLabel }))
  const budget = budgets.find(item => item.cost === preferredCost) || budgets.find(item => item.isDefault)
  const match = (item: { play: string; form: Form; role: Role; cost: number }) => item.play === play && (item.form || 'single') === form && item.role === role && item.cost === budget?.cost
  const plan = capture?.plans.find(match)
  const result = detail?.results.find(match)
  const explanation = detail?.explanations?.find(match)
  const pool = plan?.structure?.zones[0]?.pool
  const peerPool = game === 'kl8' && play === 'pick3' && form === 'multiple' && (pool?.length === 6 || pool?.length === 7)
    ? capture?.plans.find(item => item.play === play && item.form === form && item.role === role &&
      item.structure?.zones[0]?.pool.length === (pool.length === 6 ? 7 : 6))?.structure?.zones[0].pool
    : undefined
  const sharedNumbers = pool && peerPool ? pool.filter(number => peerPool.includes(number)).length : 0

  function download() {
    if (!detail) return
    const { archive, draw, results } = detail
    const file = new Blob([JSON.stringify({ archive, draw, results }, null, 2)], { type: 'application/json' })
    const url = URL.createObjectURL(file)
    const link = document.createElement('a')
    link.href = url
    link.download = game + '-' + selected + '-archive.json'
    link.click()
    window.setTimeout(() => URL.revokeObjectURL(url), 1000)
    notice('档案已导出。')
  }

  return <>
    <PageIntro title="留档记录" description="查看开奖前冻结的原方案、逐注结算与漏选依据。" game={game} navigate={navigate} page="archives" />
    {selected ? <div className="archive-layout">
      <section className="panel archive-list">
        <PanelHeading title="期次" meta={(rows.data?.length || 0) + ' 份档案'} action={<span className="feature-icon neutral"><Archive size={18} /></span>} />
        <div>{rows.data?.map(row => <button type="button" key={row.issue} className={selected === row.issue ? 'selected' : ''} aria-pressed={selected === row.issue} onClick={() => navigate('archives', game, row.issue + search)}>
          <span><strong>第 {row.issue} 期</strong><small>{dateLabel(row.date)} · {row.settled ? '已结算' : row.excluded ? '已排除' : row.revision ? '待奖额公布' : '等待开奖'}</small></span>
        </button>)}</div>
      </section>
      {detail && capture && plan ? <div className="archive-detail">
        <section className="panel full-plan">
          <PanelHeading title={'第 ' + capture.issue.issue + ' 期'} meta={'冻结于 ' + fullTime(capture.frozenAt) + ' · 第 ' + capture.inputIssue + ' 期数据截止'}
            action={<button type="button" className="secondary" onClick={download}><Download size={16} />导出档案</button>} />
          <div className="archive-setting">
            <div className="segmented" role="group" aria-label="冻结档案类型">{archiveTypes.map(type => {
              const available = forms.filter(option => type.fits(option.id))
              const target = available.find(option => option.id === 'multiple_both') || available[0]
              if (!target) return null
              const active = type.fits(form)
              return <button type="button" key={type.label} className={active ? 'active' : ''} aria-pressed={active} onClick={() => {
                if (!active) { setForm(target.id); setCost(undefined) }
              }}>{type.label}</button>
            })}</div>
          </div>
          <div className="archive-setting">
            <PlaySelect game={game} options={archivedPlays} value={play} onChange={value => { setPlay(value); setCost(undefined) }} />
            <FormSelect forms={forms} value={form} onChange={value => { setForm(value); setCost(undefined) }} />
            {form !== 'single' && budget && <BudgetSelect budgets={budgets} budget={budget} onChange={setCost} />}
            <label><span>策略</span><select value={role} aria-label="档案策略" onChange={event => setRole(event.target.value as Role)}>{roles.map(value => <option key={value} value={value}>{roleLabels[value]}</option>)}</select></label>
            <Status type={!result ? (detail.draw ? 'excluded' : 'frozen') : result.prize != null ? 'settled' : 'prizes'} />
          </div>
          {form !== 'single' && preferredCost != null && preferredCost !== budget?.cost && <p className="hint">本期没有 {money(preferredCost)} 成本档，已显示默认档。</p>}
          {form.startsWith('multiple') && budget && <FrozenBudgetList plans={frozenPlans} selectedCost={budget.cost} onChange={setCost} />}
          {detail.draw && <div className="archive-draw"><div><small>开奖号码 · 修订 {detail.draw.revision}</small><Balls game={game} ticket={detail.draw} /></div><a className="text-button" href={detail.draw.source} target="_blank" rel="noreferrer">官方公告 </a></div>}
          <div className="plan-summary">
            <span className="feature-icon"><LockKeyhole size={19} /></span><div><strong>{[plan.name, plan.presetLabel].filter(Boolean).join(' · ')}</strong><span>{plan.reasons[0]}</span></div>
            <div className="plan-cost"><strong>{money(plan.cost)}</strong><span>模拟成本 · {plan.tickets.length} 注</span>
              {result && <><strong>{money(result.prize)}</strong><span>模拟奖金</span></>}</div>
          </div>
          {plan.structure && <StructureSummary structure={plan.structure} game={game} winning={result ? detail.draw || undefined : undefined} />}
          {pool && peerPool && <div className="hint"><Info size={16} /><span>与同策略 {peerPool.length} 码档共用 {sharedNumbers} 个号码，两档合计覆盖 {pool.length + peerPool.length - sharedNumbers} 个不同号码。</span></div>}
          <ReviewedTickets key={[selected, play, form, plan.cost, role].join('/')} game={game} plan={plan} result={result} winning={detail.draw} />
          <div className="panel-tail">
            <button type="button" className="secondary" onClick={() => onPurchase({
              plan, issue: capture.issue, playLabel: archivedPlays && archivedPlays.length > 1 ? archivedPlays.find(item => item.id === play)?.label : undefined,
            })}>记为已购</button>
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
  const [play, setPlay] = useState(params.get('play') || games[game].defaultPlay)
  const [preferredHistory, setHistorical] = useState<boolean | undefined>(params.has('historical') ? params.get('historical') === 'true' : undefined)
  const [preferredLimit, setLimit] = useState<number>()
  const [preferredForm, setForm] = useState<Form>((params.get('form') || 'single') as Form)
  const [preferredCost, setCost] = useState<number | undefined>(Number(params.get('cost')) || undefined)
  const [replayIssue, setReplayIssue] = useState<string>()
  const archiveCount = overview?.archiveCount
  useEffect(() => {
    if (archiveCount !== undefined) setHistorical(current => current ?? (archiveCount === 0))
  }, [archiveCount])
  const historical = preferredHistory ?? (archiveCount === 0)
  const limit = preferredLimit ?? (historical ? 50 : 20)
  const forms = formOptions(overview, play)
  const form = forms.some(item => item.id === preferredForm) ? preferredForm : 'single'
  const filters = new URLSearchParams({ game, play, form })
  const loadingScope = !overview && (preferredHistory === undefined || preferredForm !== 'single')
  const budgets = useRemote<BudgetOption[]>(form !== 'single' ? '/api/archives/budgets?' + filters : null)
  const budget = budgets.data?.find(item => preferredCost == null ? item.isDefault : item.cost === preferredCost)
  const query = new URLSearchParams(filters)
  query.set('historical', String(historical))
  query.set('limit', String(limit))
  if (budget) query.set('cost', String(budget.cost))
  const comparison = useRemote<Comparison>(!loadingScope && (form === 'single' || budget) ? '/api/compare?' + query : null, version)
  const result = comparison.data
  const loading = loadingScope || budgets.loading || comparison.loading
  const error = budgets.error || comparison.error || (form !== 'single' && budgets.data && !budget ? '当前票型没有此成本档。' : null)

  function archiveTarget(issue: string) {
    const search = new URLSearchParams({ play, form })
    if (budget) search.set('cost', String(budget.cost))
    return issue + '?' + search
  }

  return <>
    <PageIntro title="策略复盘" description="按同一期次、玩法、票型和成本比较主策略、实验策略和随机对照。" game={game} navigate={navigate} page="review" />
    <div className="panel control-strip">
      <div><span>复盘类型</span><div className="segmented">
        <button type="button" aria-pressed={!historical} className={historical ? '' : 'active'} onClick={() => { setHistorical(false); setReplayIssue(undefined) }}>留档实绩</button>
        <button type="button" aria-pressed={historical} className={historical ? 'active' : ''} onClick={() => setHistorical(true)}>历史回放</button>
      </div></div>
      <PlaySelect game={game} options={overview?.plays} value={play} onChange={value => { setPlay(value); setCost(undefined); setReplayIssue(undefined) }} />
      <FormSelect forms={forms} value={form} onChange={value => { setForm(value); setCost(undefined); setReplayIssue(undefined) }} />
      {budget && budgets.data && <BudgetSelect budgets={budgets.data} budget={budget} onChange={value => { setCost(value); setReplayIssue(undefined) }} />}
      <label><span>期次范围</span><select aria-label="期次范围" value={limit} onChange={event => setLimit(Number(event.target.value))}>{[7, 10, 20, 30, 40, 50].map(n => <option value={n} key={n}>最近 {n} 期</option>)}</select></label>
    </div>
    {result && result.rows.length > 0 ? <>
      {historical && result.validation && <ReplayValidationPanel validation={result.validation} />}
      <section className="panel comparison-summary">
        <PanelHeading title={historical ? '逐期票组汇总' : '真实留档对照'} meta={'共同期次 ' + result.rows.length + ' 期 · 奖额完整 ' + result.qualified + ' 期 · 每套每期 ' + money(result.rows[0].results[0].cost) + ' / ' + result.rows[0].results[0].ticketCount + ' 注'}
          action={<span className="feature-icon"><FlaskConical size={20} /></span>} />
        {result.metrics.length > 0 ? <div className="compare-grid">{result.metrics.map(metric => <article className="metric-card" key={metric.role}>
          <div className="metric-role"><i className={metric.role} />{roleLabels[metric.role]}</div><h3>{money(metric.prize - metric.cost)}</h3>
          <span>累计模拟净额 · {metric.winIssues}/{metric.draws} 期见奖</span>
          <dl><div><dt>成本</dt><dd>{money(metric.cost)}</dd></div><div><dt>奖金</dt><dd>{money(metric.prize)}</dd></div>
            <div><dt>回本期数</dt><dd>{metric.breakEvenIssues}/{metric.draws}</dd></div>
            {game === 'kl8' && <div><dt>整组零命中期数</dt><dd>{metric.zeroHitIssues}/{metric.draws}</dd></div>}
            {game === 'kl8' && Number(play.slice(4)) >= 7 && <div><dt>有正向命中奖的期数</dt><dd>{metric.positiveWinIssues}/{metric.draws}</dd></div>}
            {metric.largestPeriodPrize && <div><dt>单期最高奖金 · {metric.largestPeriodPrize.issue}</dt><dd>{money(metric.largestPeriodPrize.prize)}</dd></div>}
            {metric.largestTicketPrize && <div><dt>单注最高奖金 · {metric.largestTicketPrize.issue}</dt><dd>{money(metric.largestTicketPrize.prize)}</dd></div>}
            {!historical && metric.pairedMeanDelta != null && <div><dt>每期较随机净额差</dt><dd>{money(metric.pairedMeanDelta)}</dd></div>}
            {!historical && metric.pairedInterval && <div><dt>近似 95% 区间</dt><dd>{money(metric.pairedInterval[0])} 至 {money(metric.pairedInterval[1])}</dd></div>}
          </dl><small>{metric.version}</small>
        </article>)}</div> : <div className="hint"><Info size={16} />{result.mixedVersions ? '存在多个策略版本，请按下方逐期查看。' : '暂时没有三个方案的奖额均已公布的期次。'}</div>}
        <div className="hint"><Info size={16} /><span>{historical ? '每期只使用该期之前的开奖数据生成方案。此处及下方逐期表展示固定一组随机票。' : '这里只统计开奖前实际冻结的票组。'} {form === 'single' ? '每组票采用相同注数。' : '各组使用同一票型，按实际展开注数计算。'} {game === 'kl8' && Number(play.slice(4)) >= 7 && '见奖率含零命奖，号码池命中可在逐期明细查看。'}</span></div>
      </section>
      <section className="panel data-panel">
        <PanelHeading title="逐期对照" action={<span className="feature-icon neutral"><BarChart3 size={18} /></span>} />
        <div className="table-wrap"><table className="comparison-table"><thead><tr><th>期号 / 日期</th>{roles.map(role => <th key={role}>{roleLabels[role]}净额</th>)}<th>{historical ? '明细' : '档案'}</th></tr></thead><tbody>{
          [...result.rows].reverse().map(row => <tr key={row.issue}>
            <td><strong>{row.issue}</strong><small>{row.date}</small></td>
            {roles.map(role => { const item = row.results.find(value => value.role === role); return <td key={role}>
              {item?.prize == null ? '待公布' : money(item.prize - item.cost)}
              {item && <><small>{item.wins} 注中奖</small>{game === 'kl8' && <small>整组命中 {item.coveredMain} 个</small>}</>}
            </td> })}
            <td>{historical ? <button type="button" className="text-button" aria-expanded={replayIssue === row.issue}
              aria-label={'查看第 ' + row.issue + ' 期回放明细'} onClick={() => setReplayIssue(row.issue)}>查看明细</button> :
              <button type="button" className="text-button" onClick={() => navigate('archives', game, archiveTarget(row.issue))}>查看档案</button>}</td>
          </tr>)
        }</tbody></table></div>
      </section>
      {historical && replayIssue && result.rows.some(row => row.issue === replayIssue) &&
        <ReplayInspection key={game + '/' + replayIssue} game={game} issue={replayIssue} play={play} form={form} budget={budget} limit={limit} version={version}
          close={() => setReplayIssue(undefined)} />}
    </> : <section className="panel">
      <Empty title={historical ? '没有足够的历史开奖样本' : '当前成本档暂无已开奖的留档'} loading={loading} error={error}>
        {historical ? '至少需要 11 期官方数据，前 10 期用于预热。' : '本档在开奖前冻结后，开奖数据同步时会自动结算。可先查看同成本的历史回放。'}
      </Empty>
      {!historical && !loading && !error && <div className="panel-tail centered"><button type="button" className="secondary" onClick={() => setHistorical(true)}>查看历史回放</button></div>}
    </section>}
  </>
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
    </div>
    {row ? <>
      <DiagnosisPanel game={game} plan={row.plan} result={row.result} guide={row.guide} />
      <section className="panel full-plan replay-tickets">
        <PanelHeading title="逐注核对" meta={row.plan.name} />
        {row.plan.structure && <StructureSummary game={game} structure={row.plan.structure} winning={row.draw} />}
        <ReviewedTickets key={role} game={game} plan={row.plan} result={row.result} winning={row.draw} />
      </section>
      <PlanEvidence game={game} plan={row.plan} inputIssue={row.inputIssue} />
    </> : <section className="panel"><Empty title="暂无回放明细" loading={replay.loading} error={replay.error} /></section>}
  </section>
}
