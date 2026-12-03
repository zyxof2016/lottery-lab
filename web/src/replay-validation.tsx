import { FlaskConical, Info } from 'lucide-react'
import { PanelHeading, roleLabels } from './shared'
import type { ReplayValidation, ValidationSegment } from './types'

const rate = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1 })
const points = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1, signDisplay: 'exceptZero' })
const currency = new Intl.NumberFormat('zh-CN', {
  style: 'currency', currency: 'CNY', minimumFractionDigits: 0, maximumFractionDigits: 2, signDisplay: 'exceptZero',
})

function signedMoney(value: number | null) {
  return value == null ? '—' : currency.format(value / 100)
}

function Period({ title, segment }: { title: string; segment: ValidationSegment }) {
  return <tr>
    <th scope="row">{title}<small>第 {segment.firstIssue} 至 {segment.lastIssue} 期</small><small>{segment.issues} 期 · 奖额齐全 {segment.payoutIssues} 期</small></th>
    <td>{rate.format(segment.randomWinRate)}% 见奖
      {segment.randomBreakEvenRate != null && <small>{rate.format(segment.randomBreakEvenRate)}% 回本</small>}
    </td>
    {segment.strategies.map(strategy => <td key={strategy.role}>
      {signedMoney(strategy.meanNetDelta)}<small>见奖率 {points.format(strategy.winRateDelta)} 个百分点</small>
      {strategy.breakEvenRateDelta != null && <small>回本率 {points.format(strategy.breakEvenRateDelta)} 个百分点</small>}
    </td>)}
  </tr>
}

export function ReplayValidationPanel({ validation }: { validation: ReplayValidation }) {
  const { overall, earlier, later, randomRuns } = validation
  return <section className="panel comparison-summary" aria-label="分段复核">
    <PanelHeading title="分段复核" meta={'每期 ' + randomRuns + ' 组同成本随机对照 · 共 ' + overall.issues + ' 期'}
      action={<span className="feature-icon"><FlaskConical size={20} /></span>} />
    <div className="compare-grid validation-grid">{overall.strategies.map(strategy => <article className="metric-card" key={strategy.role}>
      <div className="metric-role"><i className={strategy.role} />{roleLabels[strategy.role]}</div>
      <h3>{signedMoney(strategy.meanNetDelta)}</h3>
      <span>每期平均净额差 · 奖额齐全 {overall.payoutIssues} 期</span>
      <dl>
        <div><dt>至少中一注的期次占比</dt><dd>{rate.format(strategy.winRate)}%（{points.format(strategy.winRateDelta)} 个百分点）</dd></div>
        {strategy.breakEvenRate != null && strategy.breakEvenRateDelta != null && <div><dt>回本期次占比</dt><dd>{rate.format(strategy.breakEvenRate)}%（{points.format(strategy.breakEvenRateDelta)} 个百分点）</dd></div>}
        {strategy.largestImpact && <>
          <div><dt>影响最大 · 第 {strategy.largestImpact.issue} 期</dt><dd>{signedMoney(strategy.largestImpact.delta)}</dd></div>
          <div><dt>移除该期后的平均净额差</dt><dd>{signedMoney(strategy.netDeltaWithoutLargest)}</dd></div>
        </>}
      </dl>
    </article>)}</div>
    {earlier && later && <div className="table-wrap" tabIndex={0} role="region" aria-label="前后两段复核数据">
      <table className="comparison-table validation-table">
        <thead><tr><th scope="col">回放区间</th><th scope="col">随机对照</th><th scope="col">主策略每期净额差</th><th scope="col">实验策略每期净额差</th></tr></thead>
        <tbody><Period title="前段" segment={earlier} /><Period title="后段" segment={later} /></tbody>
      </table>
    </div>}
    <div className="hint"><Info size={16} /><span>差值均相对随机对照均值。净额和回本率只比较所有票组奖额齐全的期次。移除单期可查看该期对结果的影响。</span></div>
  </section>
}
