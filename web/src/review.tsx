import { useEffect, useRef, useState } from 'react'
import { Archive, BarChart3, Download, FlaskConical, Info, LockKeyhole } from 'lucide-react'
import { PageIntro, TicketRows, type Navigate } from './pages'
import type { PlanPurchase } from './ledger-entry'
import { DiagnosisPanel, PlanEvidence } from './plan-evidence'
import { ReplayValidationPanel } from './replay-validation'
import { Balls, dateLabel, Empty, formOptions, FormSelect, fullTime, games, money, PanelHeading, PlaySelect, roleLabels, roles, singleForm, Status, StructureSummary, useRemote } from './shared'
import type { ArchiveDetail, ArchiveRow, Comparison, Form, Game, GameOverview, ReplayDetail, Role } from './types'

type Props = { game: Game; overview?: GameOverview; version: string; navigate: Navigate }

export function ArchivesPage({ game, overview, version, issue, navigate, notice, onPurchase }: Props & {
  issue?: string; notice: (text: string) => void; onPurchase: (selection: PlanPurchase) => void
}) {
  const rows = useRemote<ArchiveRow[]>('/api/archives?game=' + game, version)
  const selected = issue || rows.data?.[0]?.issue
  const record = useRemote<ArchiveDetail>(selected ? '/api/archives/' + game + '/' + selected : null, version)
  const [play, setPlay] = useState(games[game].defaultPlay)
  const [role, setRole] = useState<Role>('primary')
  const [preferredForm, setForm] = useState<Form>('single')
  const detail = record.data
  const capture = detail?.archive.capture
  const archivedPlays = overview?.plays.filter(option => capture?.plans.some(item => item.play === option.id))
  const forms = capture?.plans.filter(item => item.play === play && item.role === 'primary')
    .map(item => item.structure ? { id: item.form, label: item.structure.label } : singleForm) || [singleForm]
  const form = forms.some(item => item.id === preferredForm) ? preferredForm : 'single'
  const plan = capture?.plans.find(item => item.play === play && (item.form || 'single') === form && item.role === role)
  const result = detail?.results.find(item => item.play === play && (item.form || 'single') === form && item.role === role)
  const explanation = detail?.explanations?.find(item => item.play === play && item.form === form && item.role === role)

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
        <div>{rows.data?.map(row => <button type="button" key={row.issue} className={selected === row.issue ? 'selected' : ''} aria-pressed={selected === row.issue} onClick={() => navigate('archives', game, row.issue)}>
          <span><strong>第 {row.issue} 期</strong><small>{dateLabel(row.date)} · {row.settled ? '已结算' : row.excluded ? '已排除' : row.revision ? '待奖额公布' : '等待开奖'}</small></span>
        </button>)}</div>
      </section>
      {detail && capture && plan ? <div className="archive-detail">
        <section className="panel full-plan">
          <PanelHeading title={'第 ' + capture.issue.issue + ' 期'} meta={'冻结于 ' + fullTime(capture.frozenAt) + ' · 第 ' + capture.inputIssue + ' 期数据截止'}
            action={<button type="button" className="secondary" onClick={download}><Download size={16} />导出档案</button>} />
          <div className="archive-setting">
            <PlaySelect game={game} options={archivedPlays} value={play} onChange={setPlay} />
            <FormSelect forms={forms} value={form} onChange={setForm} />
            <label><span>策略</span><select value={role} aria-label="档案策略" onChange={event => setRole(event.target.value as Role)}>{roles.map(value => <option key={value} value={value}>{roleLabels[value]}</option>)}</select></label>
            <Status type={!result ? (detail.draw ? 'excluded' : 'frozen') : result.prize != null ? 'settled' : 'prizes'} />
          </div>
          {detail.draw && <div className="archive-draw"><div><small>开奖号码 · 修订 {detail.draw.revision}</small><Balls game={game} ticket={detail.draw} /></div><a className="text-button" href={detail.draw.source} target="_blank" rel="noreferrer">官方公告 </a></div>}
          <div className="plan-summary">
            <span className="feature-icon"><LockKeyhole size={19} /></span><div><strong>{plan.name}</strong><span>{plan.reasons[0]}</span></div>
            <div className="plan-cost"><strong>{money(result ? result.prize : plan.cost)}</strong><span>{result ? '模拟奖金' : '模拟成本'}</span></div>
          </div>
          {plan.structure && <StructureSummary structure={plan.structure} game={game} />}
          <TicketRows game={game} plan={plan} result={result} winning={detail.draw} />
          <div className="panel-tail">
            <button type="button" className="secondary" onClick={() => onPurchase({
              plan, issue: capture.issue, playLabel: archivedPlays && archivedPlays.length > 1 ? archivedPlays.find(item => item.id === play)?.label : undefined,
            })}>记为已购</button>
          </div>
          <div className="hint hash"><LockKeyhole size={14} />档案摘要 <code>{detail.archive.digest}</code></div>
        </section>
        {result ? <DiagnosisPanel game={game} result={result} diagnoses={explanation?.diagnoses} guide={detail.guides?.[play]} />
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

export function ReviewPage({ game, overview, version, navigate }: Props) {
  const [play, setPlay] = useState(games[game].defaultPlay)
  const [preferredHistory, setHistorical] = useState<boolean>()
  const [preferredLimit, setLimit] = useState<number>()
  const [preferredForm, setForm] = useState<Form>('single')
  const [replayIssue, setReplayIssue] = useState<string>()
  const historical = preferredHistory ?? (overview?.archiveCount === 0)
  const limit = preferredLimit ?? (historical ? 50 : 20)
  const forms = formOptions(overview, play)
  const form = forms.some(item => item.id === preferredForm) ? preferredForm : 'single'
  const comparison = useRemote<Comparison>('/api/compare?game=' + game + '&play=' + play + '&form=' + form + '&historical=' + historical + '&limit=' + limit, version)
  const result = comparison.data

  return <>
    <PageIntro title="策略复盘" description="按同一期次、玩法、票型和成本比较主策略、实验策略和随机对照。" game={game} navigate={navigate} page="review" />
    <div className="panel control-strip">
      <div><span>复盘类型</span><div className="segmented">
        <button type="button" aria-pressed={!historical} className={historical ? '' : 'active'} onClick={() => setHistorical(false)}>留档实绩</button>
        <button type="button" aria-pressed={historical} className={historical ? 'active' : ''} onClick={() => setHistorical(true)}>历史回放</button>
      </div></div>
      <PlaySelect game={game} options={overview?.plays} value={play} onChange={setPlay} />
      <FormSelect forms={forms} value={form} onChange={setForm} />
      <label><span>期次范围</span><select aria-label="期次范围" value={limit} onChange={event => setLimit(Number(event.target.value))}>{[10, 20, 40, 50].map(n => <option value={n} key={n}>最近 {n} 期</option>)}</select></label>
    </div>
    {result && result.rows.length > 0 ? <>
      {historical && result.validation && <ReplayValidationPanel validation={result.validation} />}
      <section className="panel comparison-summary">
        <PanelHeading title={historical ? '逐期票组汇总' : '真实留档对照'} meta={'共同期次 ' + result.rows.length + ' 期 · 奖额完整 ' + result.qualified + ' 期 · 每套每期 ' + (result.rows[0].results[0]?.ticketCount || 8) + ' 注'}
          action={<span className="feature-icon"><FlaskConical size={20} /></span>} />
        {result.metrics.length > 0 ? <div className="compare-grid">{result.metrics.map(metric => <article className="metric-card" key={metric.role}>
          <div className="metric-role"><i className={metric.role} />{roleLabels[metric.role]}</div><h3>{money(metric.prize - metric.cost)}</h3>
          <span>累计模拟净额 · {metric.winIssues}/{metric.draws} 期见奖</span>
          <dl><div><dt>成本</dt><dd>{money(metric.cost)}</dd></div><div><dt>奖金</dt><dd>{money(metric.prize)}</dd></div>
            {!historical && metric.pairedMeanDelta != null && <div><dt>每期较随机净额差</dt><dd>{money(metric.pairedMeanDelta)}</dd></div>}
            {!historical && metric.pairedInterval && <div><dt>近似 95% 区间</dt><dd>{money(metric.pairedInterval[0])} 至 {money(metric.pairedInterval[1])}</dd></div>}
          </dl><small>{metric.version}</small>
        </article>)}</div> : <div className="hint"><Info size={16} />{result.mixedVersions ? '存在多个策略版本，请按下方逐期查看。' : '暂时没有三个方案的奖额均已公布的期次。'}</div>}
        <div className="hint"><Info size={16} /><span>{historical ? '每期只使用该期之前的开奖数据生成方案。此处及下方逐期表展示固定一组随机票。' : '这里只统计开奖前实际冻结的票组。'} {form === 'single' ? '每组票采用相同注数。' : '各组使用同一票型，按实际展开注数计算。'}</span></div>
      </section>
      <section className="panel data-panel">
        <PanelHeading title="逐期对照" action={<span className="feature-icon neutral"><BarChart3 size={18} /></span>} />
        <div className="table-wrap"><table className="comparison-table"><thead><tr><th>期号 / 日期</th>{roles.map(role => <th key={role}>{roleLabels[role]}净额</th>)}<th>{historical ? '明细' : '档案'}</th></tr></thead><tbody>{
          [...result.rows].reverse().map(row => <tr key={row.issue}>
            <td><strong>{row.issue}</strong><small>{row.date}</small></td>
            {roles.map(role => { const item = row.results.find(value => value.role === role); return <td key={role}>{item?.prize == null ? '待公布' : money(item.prize - item.cost)}<small>{item?.wins || 0} 注见奖</small></td> })}
            <td>{historical ? <button type="button" className="text-button" aria-expanded={replayIssue === row.issue}
              aria-label={'查看第 ' + row.issue + ' 期回放明细'} onClick={() => setReplayIssue(row.issue)}>查看明细</button> :
              <button type="button" className="text-button" onClick={() => navigate('archives', game, row.issue)}>查看档案</button>}</td>
          </tr>)
        }</tbody></table></div>
      </section>
      {historical && replayIssue && result.rows.some(row => row.issue === replayIssue) &&
        <ReplayInspection key={game + '/' + replayIssue} game={game} issue={replayIssue} play={play} form={form} limit={limit} version={version}
          close={() => setReplayIssue(undefined)} />}
    </> : <section className="panel">
      <Empty title={historical ? '没有足够的历史开奖样本' : '暂无已开奖的留档方案'} loading={comparison.loading} error={comparison.error}>
        {historical ? '至少需要 11 期官方数据，前 10 期用于预热。' : '开奖后会在这里对照每期冻结的三套策略。'}
      </Empty>
      {!historical && !comparison.loading && <div className="panel-tail centered"><button type="button" className="secondary" onClick={() => setHistorical(true)}>查看历史回放</button></div>}
    </section>}
  </>
}

function ReplayInspection({ game, issue, play, form, limit, version, close }: {
  game: Game; issue: string; play: string; form: Form; limit: number; version: string; close: () => void
}) {
  const [role, setRole] = useState<Role>('primary')
  const anchor = useRef<HTMLElement>(null)
  const request = '/api/replay/' + game + '/' + issue + '?' + new URLSearchParams({ play, form, role, limit: String(limit) })
  const replay = useRemote<ReplayDetail>(request, version, true)
  const row = replay.data
  useEffect(() => {
    anchor.current?.focus({ preventScroll: true })
    anchor.current?.scrollIntoView({ block: 'start' })
  }, [])
  return <section ref={anchor} className="replay-inspection" aria-label={'第 ' + issue + ' 期回放明细'} tabIndex={-1}>
    <div className="panel">
      <PanelHeading title={'第 ' + issue + ' 期回放明细'} meta={row ? '开奖样本截止第 ' + row.inputIssue + ' 期' : undefined}
        action={<button type="button" className="secondary" onClick={close}>关闭明细</button>} />
      <div className="archive-setting">
        <label><span>回放策略</span><select aria-label="回放策略" value={role} onChange={event => setRole(event.target.value as Role)}>
          {roles.map(value => <option key={value} value={value}>{roleLabels[value]}</option>)}
        </select></label>
      </div>
      {row && <div className="archive-draw"><div><small>实际开奖号码</small><Balls game={game} ticket={row.draw} /></div></div>}
    </div>
    {row ? <>
      <DiagnosisPanel game={game} result={row.result} guide={row.guide} />
      <section className="panel full-plan replay-tickets">
        <PanelHeading title="逐注核对" meta={row.plan.name} />
        {row.plan.structure && <StructureSummary game={game} structure={row.plan.structure} />}
        <TicketRows game={game} plan={row.plan} result={row.result} winning={row.draw} />
      </section>
      <PlanEvidence game={game} plan={row.plan} inputIssue={row.inputIssue} />
    </> : <section className="panel"><Empty title="暂无回放明细" loading={replay.loading} error={replay.error} /></section>}
  </section>
}
