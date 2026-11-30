import { useMemo, useState } from 'react'
import {
  BarChart3, Calculator, ChevronDown, Clipboard, ExternalLink, FileText, History,
  Info, Layers3, LockKeyhole, Radar, ScanLine, Search, Sparkles, WalletCards,
} from 'lucide-react'
import type { PlanPurchase } from './ledger-entry'
import { PlanSizing } from './plan-sizing'
import {
  Balls, dateLabel, Empty, formatDate, frequencies, fullTime, formOptions, FormSelect, GameMark, games, GameTabs,
  money, pad, PanelHeading, PlaySelect, roleLabels, roles, Status, StructureSummary, timeLabel, uniqueCount, useRemote, type TrendZone,
} from './shared'
import type { Draw, Form, Game, GameOverview, Overview, Page, Plan, PlanResult, Preview, Role } from './types'

export type Navigate = (page: Page, game?: Game, issue?: string) => void
type Common = { game: Game; version: string; navigate: Navigate }

type DashboardProps = Common & { selected?: GameOverview; overview?: Overview; now: string }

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
        <p>{next ? games[game].label + ' · ' + dateLabel(next.date) + ' ' + timeLabel(next.drawAt) : '官方数据同步后显示期次'}</p>
        <div className="hero-next-footer"><Status type={selected?.phase || 'no-data'} />{next && <span>预计时间 · 北京时间</span>}</div>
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

export function TicketRows({ game, plan, result, limit, winning }: { game: Game; plan: Plan; result?: PlanResult; limit?: number; winning?: Draw | null }) {
  const grouped = plan.play === 'group3' || plan.play === 'group6'
  const mainLabel = game === 'qlc' ? '基本号码' : game === 'qxc' ? '前六位' : grouped ? '号码' : games[game].positions.length ? '位置' : '主区'
  const extraLabel = game === 'qlc' ? '特别号码' : games[game].zones.find(([id]) => id === 'extra')?.[1]
  return <div className="ticket-rows">
    {plan.tickets.slice(0, limit).map((ticket, index) => {
      const outcome = result?.outcomes[index]
      return <details className="ticket-row" key={index}>
        <summary>
          <span className="ticket-index">第 {index + 1} 注</span><Balls game={game} ticket={ticket} winning={outcome ? winning : null} grouped={grouped} />
          {outcome && <span className={'ticket-outcome' + (outcome.grade ? ' won' : '')}>{outcome.grade || '未中奖'}{outcome.grade && ' · ' + money(outcome.prize)}</span>}
          <ChevronDown size={16} className="ticket-chevron" />
        </summary>
        <div className="ticket-reason">{plan.ticketReasons[index] || plan.reasons[0]}{outcome && <span>核对结果：{mainLabel} {outcome.main} 个{extraLabel ? '，' + extraLabel + ' ' + outcome.extra + ' 个' : ''}。</span>}</div>
      </details>
    })}
  </div>
}

export function PlanPage({ game, overview, version, navigate, notice, onPurchase }: Common & {
  overview?: GameOverview; notice: (text: string) => void; onPurchase: (selection: PlanPurchase) => void
}) {
  const [play, setPlay] = useState(games[game].defaultPlay)
  const [count, setCount] = useState(8)
  const [role, setRole] = useState<Role>('primary')
  const [preferredForm, setForm] = useState<Form>('single')
  const [customMode, setCustomMode] = useState(false)
  const [selectedSizes, setSelectedSizes] = useState<string>()
  const forms = formOptions(overview, play)
  const form = forms.some(item => item.id === preferredForm) ? preferredForm : 'single'
  const custom = form !== 'single' && customMode
  const query = new URLSearchParams({ game, play, form, count: String(form === 'single' ? count : 8), role })
  if (custom && selectedSizes) query.set('sizes', selectedSizes)
  const resource = useRemote<Preview | null>(custom && !selectedSizes ? null : '/api/preview?' + query, version)
  const preview = resource.data
  const plan = preview?.plan
  const playLabel = overview && overview.plays.length > 1
    ? overview.plays.find(option => option.id === plan?.play)?.label
    : undefined

  async function copy() {
    if (!plan || !preview) return
    const zones = plan.structure?.zones.map(zone => zone.label + ' ' +
      (zone.fixed.length ? '胆码 ' + zone.fixed.map(n => pad(n, game)).join(' ') + ' · 拖码 ' : '') +
      zone.pool.map(n => pad(n, game)).join(' ')) || []
    const title = [games[game].label + ' 第 ' + preview.issue.issue + ' 期', playLabel, plan.structure?.label || '单式', plan.name].filter(Boolean).join(' · ')
    const text = [title,
      plan.tickets.length + ' 注 · 模拟成本 ' + money(plan.cost),
      ...zones,
      ...plan.tickets.map((ticket, i) => (i + 1) + '. ' + ticket.main.map(n => pad(n, game)).join(' ') + (ticket.extra.length ? ' + ' + ticket.extra.map(n => pad(n, game)).join(' ') : ''))].join('\n')
    try {
      await navigator.clipboard.writeText(text)
      notice('票组已复制。')
    } catch {
      notice('当前浏览器无法写入剪贴板。')
    }
  }

  return <>
    <PageIntro title="推荐方案" description="选择票型和策略，查看号码池和模拟成本。" game={game} navigate={navigate} page="plan" />
    <div className="panel control-strip plan-controls">
      <PlaySelect game={game} options={overview?.plays} value={play} onChange={value => {
        setPlay(value)
        if (game !== 'dlt') setSelectedSizes(undefined)
      }} />
      <FormSelect forms={forms} value={form} onChange={value => { setForm(value); setSelectedSizes(undefined) }} />
      {form === "single" && <div><span>注数</span><div className="segmented" aria-label="选择注数">{[4, 8, 12].map(n => <button type="button" key={n} onClick={() => setCount(n)} className={n === count ? 'active' : ''} aria-pressed={n === count}>{n} 注</button>)}</div></div>}
      {form !== 'single' && <div><span>号码个数</span><div className="segmented" aria-label="号码个数">
        <button type="button" className={custom ? '' : 'active'} aria-pressed={!custom} onClick={() => { setCustomMode(false); setSelectedSizes(undefined) }}>默认</button>
        <button type="button" className={custom ? 'active' : ''} aria-pressed={custom} onClick={() => setCustomMode(true)}>自定义</button>
      </div></div>}
      <label><span>策略</span><select value={role} aria-label="策略" onChange={event => setRole(event.target.value as Role)}>{roles.map(item => <option value={item} key={item}>{roleLabels[item]}</option>)}</select></label>
    </div>
    {custom && <PlanSizing key={(game === 'dlt' ? game : play) + '/' + form} game={game} play={play} form={form} generating={resource.loading}
      clear={() => setSelectedSizes(undefined)} apply={setSelectedSizes} />}
    {plan && preview ? <div className="detail-grid">
      <section className="panel full-plan">
        <PanelHeading title={plan.name} meta={['第 ' + preview.issue.issue + ' 期', dateLabel(preview.issue.date) + ' ' + timeLabel(preview.issue.drawAt), playLabel, custom && '自定义个数'].filter(Boolean).join(' · ')} action={<Status type={preview.frozen ? 'frozen' : 'preview'} />} />
        <div className="stats-strip">
          <div><span>模拟成本</span><strong>{money(plan.cost)}</strong><small>{plan.tickets.length} 注 × {money(plan.cost / plan.tickets.length)}/注</small></div>
          <div><span>{plan.form === 'single' ? '方案注数' : '展开注数'}</span><strong>{plan.tickets.length} 注</strong></div>
          <div><span>{games[game].positions.length ? '覆盖的不同数字' : '主区覆盖'}</span><strong>{uniqueCount(plan.tickets, 'main')} 个</strong></div>
        </div>
        {plan.structure && <StructureSummary structure={plan.structure} game={game} />}
        <PlanTicketList key={[preview.issue.issue, plan.version, plan.role, plan.cost].join('/')} game={game} plan={plan} />
        <div className="panel-tail ledger-row-actions">
          <button type="button" className="ledger-primary" onClick={() => onPurchase({ plan, issue: preview.issue, playLabel })}><WalletCards size={16} />记为已购</button>
          <button type="button" className="secondary" onClick={copy}><Clipboard size={16} />复制票组</button>
          {preview.frozen && <button type="button" className="text-button" onClick={() => navigate('archives', game, preview.issue.issue)}>查看冻结档案</button>}
        </div>
      </section>
      <div className="detail-aside">
        <section className="panel info-panel">
          <PanelHeading title="推荐依据" action={<span className="feature-icon"><FileText size={18} /></span>} />
          <ul className="explanation-list">{plan.reasons.map(line => <li key={line}>{line}</li>)}</ul>
          {plan.trace.mainRanks && <details className="ranking">
            <summary>查看候选排名 <ChevronDown size={15} /></summary>
            <div className="table-wrap"><table><thead><tr><th>排名</th><th>红球</th><th>出现次数</th><th>入池</th></tr></thead>
              <tbody>{plan.trace.mainRanks.map(row => <tr key={row.number}><td>{row.rank}</td><td>{pad(row.number, game)}</td><td>{row.occurrences}</td><td>{row.rank <= (plan.trace.mainCutoff || 0) ? '是' : '—'}</td></tr>)}</tbody>
            </table></div>
          </details>}
          <dl className="key-values"><div><dt>策略版本</dt><dd>{plan.version}</dd></div><div><dt>开奖样本截止</dt><dd>第 {preview.inputIssue} 期</dd></div></dl>
        </section>
        <section className="panel info-panel archive-help">
          <PanelHeading title="自动留档" action={<span className="feature-icon neutral"><LockKeyhole size={18} /></span>} />
          <p>{custom ? '自动留档采用默认个数。按这份自定义方案购票后，可通过「记为已购」将票组存入购彩账本。' :
            '计划在 ' + fullTime(preview.issue.freezeAt) + ' 冻结各玩法和票型的主策略、实验策略和随机对照。单式每组 8 注，其余票型按实际展开结算。'}</p>
          <button type="button" className="text-button" onClick={() => navigate('archives', game)}>浏览留档记录</button>
        </section>
      </div>
    </div> : (!custom || selectedSizes) && <section className="panel"><Empty title="暂无本期方案" loading={resource.loading} error={resource.error}>可使用「同步开奖」刷新官方数据。</Empty></section>}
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

export function TrendsPage({ game, version, navigate }: Common) {
  const [window, setWindow] = useState(30)
  const [zone, setZone] = useState<TrendZone>(games[game].zones[0][0])
  const [metric, setMetric] = useState<'hits' | 'gap'>('hits')
  const rows = useRemote<Draw[]>('/api/draws?game=' + game + '&limit=' + window, version)
  const data = useMemo(() => frequencies(rows.data || [], game, zone), [rows.data, game, zone])
  const max = Math.max(1, ...data.map(row => row[metric]))
  const zones = games[game].zones
  return <>
    <PageIntro title="号码走势" description="查看不同区间的历史出现次数和当前遗漏。" game={game} navigate={navigate} page="trends" />
    <div className="panel control-strip">
      <label><span>样本区间</span><select aria-label="样本区间" value={window} onChange={event => setWindow(Number(event.target.value))}>{[15, 30, 60, 120].map(n => <option key={n} value={n}>近 {n} 期</option>)}</select></label>
      <label><span>号码范围</span><select aria-label="号码范围" value={zone} onChange={event => setZone(event.target.value as typeof zone)}>{zones.map(([id, name]) => <option value={id} key={id}>{name}</option>)}</select></label>
      <div><span>指标</span><div className="segmented"><button type="button" aria-pressed={metric === 'hits'} className={metric === 'hits' ? 'active' : ''} onClick={() => setMetric('hits')}>出现次数</button><button type="button" aria-pressed={metric === 'gap'} className={metric === 'gap' ? 'active' : ''} onClick={() => setMetric('gap')}>当前遗漏</button></div></div>
    </div>
    <section className="panel trend-full">
      <PanelHeading title={metric === 'hits' ? '号码出现次数' : '号码当前遗漏'} meta={rows.data?.length ? '实际样本 ' + rows.data.length + ' 期 · 截至第 ' + rows.data[0].issue + ' 期' : undefined}
        action={<span className="feature-icon"><Layers3 size={18} /></span>} />
      {rows.data?.length ? <>
        <div className="frequency-grid">{data.map(row => <div className="frequency-cell" key={row.number} title={row.hits === 0 ? '样本期间未出现' : undefined}>
          <span>{pad(row.number, game)}</span><strong>{metric === 'gap' && row.hits === 0 ? '≥' : ''}{row[metric]}</strong>
          <i aria-hidden="true"><b style={{ width: (row[metric] / max * 100) + '%' }} /></i>
        </div>)}</div>
        <div className="hint"><ScanLine size={16} />遗漏从最新往期开奖计数。样本内从未出现的号码标记为「≥样本期数」。</div>
      </> : <Empty title="暂无号码走势" loading={rows.loading} error={rows.error} />}
    </section>
    <div className="page-links"><button type="button" className="text-button" onClick={() => navigate('draws', game)}><History size={16} />核对历史开奖</button></div>
  </>
}
