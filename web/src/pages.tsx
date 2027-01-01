import { useEffect, useState } from 'react'
import {
  BarChart3, Calculator, ChevronDown, Clipboard, ExternalLink,
  Info, LockKeyhole, Radar, Search, Sparkles, WalletCards,
} from 'lucide-react'
import type { PlanPurchase } from './ledger-entry'
import { TierPanel } from './tiers'
import { BankerOptions, PlanSizing } from './plan-sizing'
import { Kl8Coverage } from './kl8-coverage'
import { SsqCoverage } from './ssq-coverage'
import { ExpandedSelection, PlanEvidence, TicketCheck } from './plan-evidence'
import {
  Balls, BudgetSelect, dateLabel, Empty, filterSearch, formatDate, frequencies, fullTime, formOptions, FormSelect, GameMark, games, GameTabs,
  hasProgressiveBankers, kl8PoolName, money, pad, PanelHeading, PlaySelect, roleLabels, roles, Status, StructureSummary, timeLabel, uniqueCount, useRemote,
} from './shared'
import type { BudgetOption, Draw, Game, GameOverview, Overview, Page, Plan, PlanResult, Preview, Role } from './types'

export type Navigate = (page: Page, game?: Game, issue?: string) => void
type Common = { game: Game; version: string; navigate: Navigate }

type DashboardProps = Common & { selected?: GameOverview; overview?: Overview; now: string }

function DrawCountdown({ now, drawAt }: { now: string; drawAt: string }) {
  const [seconds, setSeconds] = useState(() => Math.ceil((Date.parse(drawAt) - Date.parse(now)) / 1000))
  useEffect(() => {
    const deadline = Date.now() + Date.parse(drawAt) - Date.parse(now)
    function tick() { setSeconds(Math.ceil((deadline - Date.now()) / 1000)) }
    tick()
    const timer = window.setInterval(tick, 1000)
    return () => clearInterval(timer)
  }, [now, drawAt])
  const time = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
  return <span className="draw-countdown" role="timer">{seconds > 0
    ? '距预计开奖 ' + time.map(n => String(n).padStart(2, '0')).join(':')
    : '等待官方开奖'}</span>
}

export function Dashboard({ game, selected, overview, now, version, navigate }: DashboardProps) {
  const preview = useRemote<Preview | null>(selected?.latest ? '/api/preview?game=' + game : null, version)
  const history = useRemote<Draw[]>('/api/draws?game=' + game + '&limit=30', version)
  const plan = preview.data?.plan
  const next = selected?.next
  const [firstZone, firstLabel] = games[game].zones[0]
  const top = frequencies(history.data || [], game, firstZone)
    .sort((a, b) => b.hits - a.hits || a.number - b.number).slice(0, 8)

  return <>
    <section className="hero">
      <div className="hero-grid" />
      <div className="hero-copy">
        <div className="hero-date">{formatDate(now, { year: 'numeric', month: 'long', day: 'numeric', weekday: 'long' })}</div>
        <h1>彩票量化工作台</h1>
        <p>查官方开奖、看推荐依据，跟踪每期方案的表现。</p>
        <div className="hero-actions">
          <button type="button" className="hero-primary" onClick={() => navigate('plan', game)}><Sparkles size={17} />查看本期方案</button>
          <button type="button" className="hero-secondary" onClick={() => navigate('draws', game)}>浏览历史开奖</button>
        </div>
      </div>
      <div className="hero-next">
        <div className="hero-next-top"><span><Radar size={17} /> 下一期开奖</span><GameMark game={game} /></div>
        <strong>{next ? '第 ' + next.issue + ' 期' : games[game].label}</strong>
        <p>{next ? games[game].label + ' · ' + dateLabel(next.date) + ' ' + timeLabel(next.drawAt) + ' 北京时间' : '官方数据同步后显示期次'}</p>
        <div className="hero-next-footer"><Status type={selected?.phase || 'no-data'} />{next && <DrawCountdown now={now} drawAt={next.drawAt} />}</div>
      </div>
    </section>

    <section className="overview-draws" aria-labelledby="latest-title">
      <div className="section-heading"><div><h2 id="latest-title">最近开奖</h2><span className="section-count">{Object.keys(games).length} 个彩种</span></div>
        <button type="button" className="text-button" onClick={() => navigate('draws', game)}>全部开奖</button>
      </div>
      <div className="draw-grid">
        {(Object.keys(games) as Game[]).map(item => {
          const data = overview?.games.find(row => row.game === item)
          return <button type="button" key={item} aria-pressed={game === item} className={'draw-card panel' + (game === item ? ' selected' : '')} onClick={() => navigate('home', item)}>
            <div className="draw-card-top"><GameMark game={item} /><div><strong>{games[item].label}</strong><span>{games[item].schedule}</span></div></div>
            <div className="draw-card-mid">{data?.latest ? <Balls game={item} ticket={data.latest} size="small" limit={item === 'kl8' ? 5 : undefined} /> : <span className="muted">等待官方数据</span>}</div>
            <div className="draw-card-bottom"><span>{data?.latest ? '第 ' + data.latest.issue + ' 期' : '最新期次'}</span><span>{data?.latest ? data.latest.date.slice(5).replace('-', '月') + '日' : '—'}</span></div>
          </button>
        })}
      </div>
    </section>

    <div className="dashboard-lower">
      <section className="panel dashboard-plan">
        <PanelHeading title="本期推荐" meta={games[game].label + (next ? ' · 第 ' + next.issue + ' 期' : '')} action={plan && <Status type={preview.data?.frozen ? 'frozen' : 'preview'} />} />
        {plan ? <>
          <div className="plan-summary"><span className="feature-icon"><Sparkles size={20} /></span><div><strong>{plan.name}</strong><span>{plan.reasons[0]}</span></div><div className="plan-cost"><strong>{money(plan.cost)}</strong><span>{plan.tickets.length} 注 · 模拟成本</span></div></div>
          <TicketRows game={game} plan={plan} limit={3} />
          <div className="panel-tail"><button type="button" className="text-button" onClick={() => navigate('plan', game)}>查看完整方案与依据</button></div>
        </> : <Empty title="等待官方开奖数据" loading={preview.loading} error={preview.error}>同步后按当前彩种计算方案。</Empty>}
      </section>
      <section className="panel trend-panel">
        <PanelHeading title="号码频次" meta={games[game].label + ' · 近 ' + (history.data?.length || 30) + ' 期' + (games[game].positions.length ? ' · ' + firstLabel : '')}
          action={<span className="feature-icon neutral"><BarChart3 size={19} /></span>} />
        {history.data?.length ? <>
          <div role="img" aria-label={top.map(row => pad(row.number, game) + ' 出现 ' + row.hits + ' 次').join('，')} className="mini-chart">
            <div className="mini-chart-grid"><span /><span /><span /></div>
            {top.map((item, index) => <div className="mini-column" key={item.number}><span className="mini-value">{item.hits}</span><i className={index === 0 ? 'strong' : ''} style={{ height: (item.hits / Math.max(top[0].hits, 1) * 85) + '%' }} /><span className="mini-label">{pad(item.number, game)}</span></div>)}
          </div>
          <div className="panel-tail"><button type="button" className="text-button" onClick={() => navigate('trends', game)}>查看完整走势</button></div>
        </> : <Empty title="暂无走势数据" loading={history.loading} error={history.error} />}
      </section>
    </div>
  </>
}

export function PageIntro({ title, description, game, navigate, page }: { title: string; description: string; game: Game; navigate: Navigate; page: Page }) {
  return <>
    <header className="page-intro"><h1>{title}</h1><p>{description}</p></header>
    <GameTabs game={game} onChange={item => navigate(page, item)} />
  </>
}

export function TicketRows({ game, plan, result, limit, winning, indices }: { game: Game; plan: Plan; result?: PlanResult; limit?: number; winning?: Draw | null; indices?: number[] }) {
  const grouped = plan.play === 'group3' || plan.play === 'group6'
  return <div className="ticket-rows">
    {(indices ?? plan.tickets.map((_, index) => index)).slice(0, limit).map(index => {
      const ticket = plan.tickets[index]
      const outcome = result?.outcomes[index]
      return <details className="ticket-row" key={index}>
        <summary>
          <span className="ticket-index">第 {index + 1} 注</span><Balls game={game} ticket={ticket} winning={outcome ? winning : null} grouped={grouped} />
          {outcome && <span className={'ticket-outcome' + (outcome.grade ? ' won' : '')}>{outcome.grade || '未中奖'}{outcome.grade && ' · ' + money(outcome.prize)}</span>}
          <ChevronDown size={16} className="ticket-chevron" />
        </summary>
        <div className="ticket-reason">
          <p><strong>本注入选依据</strong>{plan.ticketReasons[index] || plan.reasons[0]}</p>
          {plan.structure && index < (plan.baseCount ?? plan.tickets.length) && <ExpandedSelection game={game} structure={plan.structure} ticket={ticket} />}
          {outcome && winning && <TicketCheck game={game} ticket={ticket} draw={winning} outcome={outcome} grouped={grouped} />}
        </div>
      </details>
    })}
  </div>
}

export function PlanPage({ game, overview, version, search, navigate, notice, onPurchase }: Common & {
  search: string
  overview?: GameOverview; notice: (text: string) => void; onPurchase: (selection: PlanPurchase) => void
}) {
  const params = new URLSearchParams(search)
  const play = overview?.plays.find(item => item.id === params.get('play'))?.id ?? games[game].defaultPlay
  const count = [4, 8, 12].find(n => n === Number(params.get('count'))) ?? 8
  const role = roles.find(item => item === params.get('role')) ?? 'primary'
  const preferredForm = params.get('form') || 'single'
  const customMode = params.get('custom') === '1'
  const selectedSizes = params.get('sizes') || undefined
  const preferredCost = Number(params.get('cost')) || undefined
  function update(changes: Record<string, string | number | undefined>) {
    const resetGoal = 'form' in changes || 'play' in changes || 'cost' in changes || 'custom' in changes || 'sizes' in changes
    navigate('plan', game, filterSearch(search, { retain: undefined, ...(resetGoal && { hitGoal: undefined, maxYuan: undefined, ssqScope: undefined, bankers: undefined }), ...changes }))
  }
  const forms = formOptions(overview, play)
  const selectedForm = forms.find(item => item.id === preferredForm)
  const form = selectedForm?.id || 'single'
  const blocked = selectedForm?.recommendationBlock
  const bankerNotice = forms.find(item => item.recommendationBlock)?.recommendationBlock
  const custom = !blocked && form !== 'single' && customMode
  const budgets = useRemote<BudgetOption[]>(!blocked && form !== 'single' && !custom ? '/api/archives/budgets?' + new URLSearchParams({ game, play, form }) : null)
  const budget = budgets.data?.find(option => option.cost === preferredCost) ?? budgets.data?.find(option => option.isDefault)
  const addedCost = game === 'dlt' && budget ? budget.ticketCount * 300 : 0
  const exceedsAddLimit = addedCost > 100_000
  const query = new URLSearchParams({ game, play, form, count: String(form === 'single' ? count : 8), role })
  if (custom && selectedSizes) query.set('sizes', selectedSizes)
  if (budget && !budget.isDefault) query.set('cost', String(budget.cost))
  const loadingForms = !overview && (preferredForm !== 'single' || params.has('play'))
  const missingBudget = !custom && form !== 'single' && preferredCost != null && !budget
  const resource = useRemote<Preview | null>(blocked || loadingForms || (custom && !selectedSizes) || missingBudget ? null : '/api/preview?' + query, version)
  const preview = resource.data
  const plan = preview?.plan
  const bestMean = plan?.trace.expectedBestMain
  const kl8Pool = game === 'kl8' && form !== 'single' && !blocked
  function strategyLabel(item: Role) {
    if (!kl8Pool || item === 'baseline') return roleLabels[item]
    let name: string | undefined
    if (plan?.role === item) name = kl8PoolName(plan.version)
    else if (!preview?.frozen) {
      if (item === 'challenger') name = form === 'multiple' ? '分组轮选' : '分区轮选去重'
      else if (form !== 'multiple') name = '递进选号胆拖'
      else name = overview && overview.drawCount < 100 ? '综合加权' : '多模型轮选'
    }
    return name ? roleLabels[item] + ' · ' + name : roleLabels[item]
  }
  const bankerOrder = plan && hasProgressiveBankers(plan.version)
    ? plan.trace.poolEvidence?.[0].picks.filter(pick => pick.banker).map(pick => pad(pick.number, game))
    : undefined
  const fullPool = plan?.structure?.zones[0].pool.length === 80
  const added = plan?.form === 'single' && plan.role === 'primary' && count > 4 ? plan.tickets.slice(count - 4) : []
  const ticketList = plan && preview && <PlanTicketList key={[preview.issue.issue, plan.version, plan.role, plan.cost, selectedSizes].join('/')} game={game} plan={plan} />
  const playLabel = overview && overview.plays.length > 1
    ? overview.plays.find(option => option.id === plan?.play)?.label
    : undefined

  async function copy(scope: 'structure' | 'full' | 'added') {
    if (!plan || !preview) return
    const zones = plan.structure?.zones.map(zone => zone.label + ' ' +
      (zone.fixed.length ? '胆码 ' + zone.fixed.map(n => pad(n, game)).join(' ') + ' · 拖码 ' : '') +
      zone.pool.map(n => pad(n, game)).join(' ')) || []
    const title = [games[game].label + ' 第 ' + preview.issue.issue + ' 期', playLabel, plan.structure?.label || '单式', plan.name].filter(Boolean).join(' · ')
    const enumerate = (tickets: Plan['tickets']) => tickets.map((ticket, i) => (i + 1) + '. ' +
      ticket.main.map(n => pad(n, game)).join(' ') + (ticket.extra.length ? ' + ' + ticket.extra.map(n => pad(n, game)).join(' ') : ''))
    const lines = scope === 'added'
      ? [title, '仅新增单式 ' + added.length + ' 注 · 不含已保留的原注', ...enumerate(added)]
      : scope === 'structure'
        ? zones
        : [title, plan.tickets.length + ' 注 · 模拟成本 ' + money(plan.cost),
          ...zones,
          '完整展开清单（每注仅计一次）', ...enumerate(plan.tickets)]
    try {
      await navigator.clipboard.writeText(lines.join('\n'))
      notice(scope === 'added' ? '已复制相邻两档之间的新增单式。' : scope === 'structure' ? '原号码组已复制。' : '票组已复制。')
    } catch {
      notice('当前浏览器无法写入剪贴板。')
    }
  }

  return <>
    <PageIntro title="推荐方案" description="复式和胆拖按一张票完整展开，单票上限 1,000 元。" game={game} navigate={navigate} page="plan" />
    <div className="panel control-strip plan-controls">
      <PlaySelect game={game} options={overview?.plays} value={play} disabledPlay={exceedsAddLimit ? 'add' : undefined} onChange={value => {
        const compatible = formOptions(overview, value).some(option => option.id === form)
        const cost = game === 'dlt' && budget && !budget.isDefault
          ? value === 'add' ? addedCost : budget.ticketCount * 200
          : undefined
        update({ play: value, cost, form: compatible ? form : undefined,
          custom: compatible && custom ? 1 : undefined, sizes: game === 'dlt' ? selectedSizes : undefined })
      }} />
      <FormSelect recommendations forms={forms} value={form} onChange={value => update({ form: value, cost: undefined, custom: undefined, sizes: undefined })} />
      {form === "single" && <div><span>注数</span><div className="segmented" aria-label="选择注数">{[4, 8, 12].map(n => <button type="button" key={n} onClick={() => update({ count: n })} className={n === count ? 'active' : ''} aria-pressed={n === count}>{n} 注</button>)}</div></div>}
      {!blocked && form !== 'single' && <div><span>号码个数</span><div className="segmented" aria-label="号码个数">
        <button type="button" className={custom ? '' : 'active'} aria-pressed={!custom} onClick={() => update({ custom: undefined, sizes: undefined })}>{form.startsWith('dantuo') ? '自动' : '默认'}</button>
        <button type="button" className={custom ? 'active' : ''} aria-pressed={custom} onClick={() => update({ custom: 1 })}>自定义</button>
      </div></div>}
      {budget && budgets.data && <BudgetSelect byCount budgets={budgets.data} budget={budget} onChange={cost => update({ cost })} />}
      <label><span>策略</span><select value={role} aria-label="策略" onChange={event => update({ role: event.target.value })}>{roles.map(item => <option value={item} key={item}>{strategyLabel(item)}</option>)}</select></label>
    </div>
    {exceedsAddLimit && <p className="hint"><Info size={16} />本档追加后为 {money(addedCost)}，超过单票 1,000 元上限。如需追加，请先选择 333 注以内的档位。</p>}
    {bankerNotice && !blocked && <p className="hint"><Info size={16} />{bankerNotice}</p>}
    {budget && preferredCost != null && budget.cost !== preferredCost && <p className="hint">该成本档已不可用，已显示默认档。</p>}
    {custom && <PlanSizing key={(game === 'dlt' ? game : play) + '/' + form} game={game} play={play} form={form} generating={resource.loading}
      sizes={selectedSizes} clear={() => { if (selectedSizes) update({ sizes: undefined }) }} apply={sizes => update({ sizes })} />}
    {blocked ? <section className="panel"><Empty title="该玩法不提供胆拖推荐">{blocked} 可手动选择其他票型。</Empty></section> :
    plan && preview ? <div className="detail-grid">
      <section className="panel full-plan">
        <PanelHeading title={plan.name} meta={['第 ' + preview.issue.issue + ' 期', dateLabel(preview.issue.date) + ' ' + timeLabel(preview.issue.drawAt), playLabel, plan.presetLabel, custom && '自定义个数'].filter(Boolean).join(' · ')} action={<Status type={preview.frozen ? 'frozen' : 'preview'} />} />
        <div className="stats-strip">
          <div><span>模拟成本</span><strong>{money(plan.cost)}</strong><small>{plan.tickets.length} 注 × {money(plan.cost / plan.tickets.length)}/注</small></div>
          {bestMean != null
            ? <div><span>单注最高均值</span><strong>{bestMean.toFixed(2)} 个</strong><small>均匀开奖理论值</small></div>
            : <div><span>{plan.form === 'single' ? '方案注数' : '展开注数'}</span><strong>{plan.tickets.length} 注</strong></div>}
          <div><span>{games[game].positions.length ? '覆盖的不同数字' : bestMean != null ? '号码池大小' : '主区覆盖'}</span><strong>{uniqueCount(plan.tickets, 'main')} 个</strong></div>
        </div>
        {bestMean != null && <p className="hint"><Info size={16} /><span>
          每期只看命中最多的一注。均值按 80 个号中随机开出 20 个计算，无法预测本期命中数。
        </span></p>}
        {preview.bankerChoices && !preview.frozen &&
          <BankerOptions game={game} choices={preview.bankerChoices} cost={plan.cost} open={params.has('bankers')}
            apply={sizes => update({ sizes, custom: 1, cost: undefined, bankers: 1 })} />}
        {game === 'kl8' && bestMean != null && plan.structure && !preview.frozen &&
          <Kl8Coverage key={[play, form, plan.cost, selectedSizes].join('/')} plan={plan} zone={plan.structure.zones[0]} params={params} apply={update} />}
        {game === 'ssq' && preview.ssqChoices && !preview.frozen &&
          <SsqCoverage key={[form, plan.cost, selectedSizes, params.get('ssqScope')].join('/')} plan={plan}
            choices={preview.ssqChoices} scope={params.get('ssqScope')} apply={update} />}
        {kl8Pool && role !== 'baseline' && <div className="strategy-choice">
          <span>{fullPool ? '本档已选满 80 个号码，主策略和实验策略覆盖相同。'
            : bankerOrder?.length ? <>
              <strong className="banker-order">加胆顺序　{bankerOrder.join(' → ')}</strong>
              {plan.role === 'primary' ? '本期选三至选十' : '本期同玩法'}共用顺序。加胆保留原胆，同玩法只加拖保留原注。新增胆码每注必选，可能排除原中奖组合。
            </>
            : plan.version.startsWith('kl8-transition-bankers-v2-') ? '单胆允许重号，多胆最多一半来自上期开奖。具体排序见下方推荐理由。'
            : plan.version.startsWith('kl8-lottery-') ? '按 lottery 快8推荐规则选号，使用此前 ' + plan.trace.sampleSize + ' 期开奖。'
              : preview.frozen ? '本期保留冻结时的策略和号码。'
                : '与同档主策略的规格和成本相同。'}</span>
          {!fullPool && <button type="button" className="text-button"
            onClick={() => update({ role: role === 'primary' ? 'challenger' : 'primary' })}>
            {role === 'primary' ? '查看同档实验策略' : '返回同档主策略'}
          </button>}
        </div>}
        <TierPanel game={game} tier={preview.tier} original={preview.plan} retained />
        {plan.form === 'single' && !!added.length && <p className="hint">包含同一期主策略前 {plan.tickets.length - added.length} 注，新增 {added.length} 注。</p>}
        {plan.structure && <StructureSummary structure={plan.structure} game={game} action={
          <button type="button" className="secondary" onClick={() => copy('structure')}><Clipboard size={16} />复制原号码组</button>
        } />}
        {!plan.structure && ticketList}
        <div className="panel-tail ledger-row-actions">
          <button type="button" className="ledger-primary" onClick={() => onPurchase({ plan, issue: preview.issue, playLabel })}><WalletCards size={16} />记为已购</button>
          <button type="button" className="secondary" onClick={() => copy('full')}><Clipboard size={16} />复制票组</button>
          {preview.frozen && <button type="button" className="text-button" onClick={() => navigate('archives', game,
            preview.issue.issue + '?' + new URLSearchParams({ play: plan.play, form: plan.form, cost: String(plan.cost), role: plan.role }))}>查看冻结档案</button>}
          {!custom && (plan.form !== 'single' || plan.tickets.length === 8) && <button type="button" className="text-button" onClick={() => navigate('review', game,
            '?' + new URLSearchParams({ play: plan.play, form: plan.form, cost: String(plan.cost), historical: 'true' }))}>同规格回放</button>}
        </div>
        {!!added.length && <details className="tier-additions">
          <summary><ChevronDown size={15} />已买上一档 {plan.tickets.length - added.length} 注？只看新增 {added.length} 注</summary>
          <p>请先核对已购票与本期上一档完全一致。下方单式已包含在整组内，请勿重复记账。</p>
          {added.map((ticket, index) => <Balls key={index} game={game} ticket={ticket} size="small" />)}
          <div className="ledger-row-actions">
            <button type="button" className="secondary" onClick={() => copy('added')}>复制新增单式</button>
            <button type="button" className="secondary" onClick={() => onPurchase({ issue: preview.issue, playLabel, plan: {
              ...plan, name: plan.name + ' · 仅新增', version: plan.version + '-added', form: 'single', structure: undefined,
              tickets: added, cost: added.length * (plan.cost / plan.tickets.length),
            } })}>只记新增 {money(added.length * (plan.cost / plan.tickets.length))}</button>
          </div>
        </details>}
        {plan.structure && ticketList}
      </section>
      <div className="detail-aside">
        {!preview.frozen && plan.role === 'primary' && plan.form.startsWith('dantuo') && !plan.trace.bankerTrial &&
          overview && overview.drawCount < 480 && <p className="hint">多轮选胆对照需要 480 期历史，当前已同步 {overview.drawCount} 期。主策略可照常使用。</p>}
        <PlanEvidence game={game} plan={plan} inputIssue={preview.inputIssue} />
        <section className="panel info-panel archive-help">
          <PanelHeading title="自动留档" action={<span className="feature-icon neutral"><LockKeyhole size={18} /></span>} />
          <p>{custom ? '按这份自定义方案购票后，可通过「记为已购」将票组存入购彩账本。' :
            overview?.phase === 'frozen' ? (preview.frozen ? '本期已冻结，可在留档记录中核对原票。' : '本期已有冻结档案。当前预览按新规则生成，原档案保持不变。') :
            '计划在 ' + fullTime(preview.issue.freezeAt) + ' 冻结各成本档的主策略、实验策略和随机对照。单式每组 8 注，其余票型按实际展开结算。'}</p>
          <button type="button" className="text-button" onClick={() => navigate('archives', game)}>浏览留档记录</button>
        </section>
      </div>
    </div> : (!custom || selectedSizes) && <section className="panel"><Empty title="暂无本期方案" loading={loadingForms || resource.loading || (missingBudget && budgets.loading)}
      error={resource.error || (missingBudget && !budgets.loading ? budgets.error || '当前票型没有此成本档。' : null)}>可使用「同步开奖」刷新官方数据。</Empty></section>}
  </>
}

function PlanTicketList({ game, plan }: { game: Game; plan: Plan }) {
  const [limit, setLimit] = useState(12)
  return <>
    <TicketRows game={game} plan={plan} limit={limit} />
    {limit < plan.tickets.length && <div className="panel-tail">
      <button type="button" className="secondary" onClick={() => setLimit(value => value + 24)}>
        展开更多（已显示 {limit} / {plan.tickets.length} 注）
      </button>
    </div>}
  </>
}

export function DrawsPage({ game, overview, version, navigate }: Common & { overview?: GameOverview }) {
  const resource = useRemote<Draw[]>('/api/draws?game=' + game + '&limit=120', version)
  const [search, setSearch] = useState('')
  const [visible, setVisible] = useState(12)
  const rows = (resource.data || []).filter(row => row.issue.includes(search.trim()) || row.date.includes(search.trim()))
  return <>
    <PageIntro title="开奖历史" description="按期号查询开奖号码和官方公布的奖额。" game={game} navigate={navigate} page="draws" />
    {overview?.sync.error && <div className="inline-alert" role="status"><Info size={16} />{overview.sync.error}</div>}
    <section className="panel data-panel">
      <PanelHeading title={games[game].label + '开奖'} meta={overview?.source || '官方数据'}
        action={<label className="search-box"><Search size={17} /><input type="search" placeholder="按期号或日期查询" aria-label="按期号或日期查询" value={search} onChange={event => { setSearch(event.target.value); setVisible(12) }} /></label>} />
      {rows.length ? <div className="draw-history">
        {rows.slice(0, visible).map(row => <div key={row.issue} className="draw-history-item">
          <details className="draw-history-row">
            <summary><div className="draw-period"><strong>第 {row.issue} 期</strong><span>{dateLabel(row.date)}</span></div><Balls game={game} ticket={row} limit={game === 'kl8' ? 10 : undefined} /><ChevronDown size={17} className="ticket-chevron" /></summary>
            <div className="draw-history-detail">
              {game === 'kl8' && <Balls game={game} ticket={row} />}
              <div className="tag-line"><span>数据修订 {row.revision}</span><span>入库 {fullTime(row.observedAt)}</span>{row.pool != null && <span>开奖后奖池 {money(row.pool)}</span>}</div>
              {Object.keys(row.prizes).length > 0 && <div className="prize-grid">{Object.entries(row.prizes).map(([key, value]) => <div key={key}><span>{key.replace(/^x(\d+)z(\d+)$/, '选$1中$2')}</span><strong>{money(value)}</strong></div>)}</div>}
              <a className="text-button" href={row.source} target="_blank" rel="noreferrer">查看官方公告 <ExternalLink size={14} /></a>
            </div>
          </details>
          <a className="draw-calculate" href={'#/calculator/' + game + '/' + row.issue} aria-label={'第 ' + row.issue + ' 期算奖'}><Calculator size={14} />算奖</a>
        </div>)}
        {visible < rows.length && <div className="panel-tail"><button type="button" className="secondary" onClick={() => setVisible(value => value + 12)}>加载更多（剩余 {rows.length - visible} 期）</button></div>}
      </div> : <Empty title={search ? '没有匹配的期次' : '暂无开奖数据'} loading={resource.loading} error={resource.error} />}
    </section>
  </>
}
