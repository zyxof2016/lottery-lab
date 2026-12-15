import { ArrowRight, ChevronDown } from 'lucide-react'
import { money, pad, PanelHeading } from './shared'
import type { Comparison, ComparisonValue, Game, Plan, PlanResult, TicketStructure, Tier } from './types'

type Zone = TicketStructure['zones'][number]

function changes(game: Game, old: Zone, next: Zone) {
  const pool = (zone: Zone) => [...new Set([...zone.fixed, ...zone.pool])].sort((a, b) => a - b)
  const before = pool(old)
  const after = pool(next)
  const labels: string[] = []
  const list = (label: string, numbers: number[]) => {
    if (numbers.length) labels.push(label + ' ' + numbers.map(n => pad(n, game)).join(' '))
  }
  list('移出', before.filter(n => !after.includes(n)))
  list('新增', after.filter(n => !before.includes(n)))
  list('胆转拖', next.pool.filter(n => old.fixed.includes(n)))
  list('拖转胆', old.pool.filter(n => next.fixed.includes(n)))
  if (old.fixed.length !== next.fixed.length) labels.push('胆码 ' + old.fixed.length + ' → ' + next.fixed.length)
  return labels.length ? <p key={next.label}><b>{next.label}覆盖 {before.length} → {after.length}</b> · {labels.join(' · ')}</p> : null
}

const net = (prize: number | null, cost: number) => prize == null ? '待公布' : money(prize - cost)

export function TierPanel({ game, tier, original, retained, onChange, result }: {
  game: Game; tier?: Tier; original: Plan; retained: boolean; onChange: (value: boolean) => void; result?: PlanResult
}) {
  const other = original.retention?.alternative
  const plan = retained && other ? other : original
  if (!tier || !plan.structure) return null
  const kept = retained ? tier.count : tier.kept
  const lost = retained ? [] : tier.settlement?.lost ?? []
  const gap = plan.structure.zones.findIndex((zone, i) => zone.fixed.length > tier.zones[i]?.fixed.length)
  const smaller = plan.structure.zones.flatMap((zone, i) => {
    const before = tier.zones[i]
    if (!before) return []
    const count = (z: Zone) => new Set([...z.fixed, ...z.pool]).size
    return count(zone) < count(before) ? [zone.label] : []
  })
  const all = kept === tier.count
  return <section className="tier-panel" aria-label="相邻成本档对比">
    <div className="tier-head">
      <strong>{tier.count} 注 <ArrowRight size={14} /> {plan.tickets.length} 注 <span>成本增加 {money(plan.cost - tier.cost)}</span></strong>
      {other && <div className="segmented" role="group" aria-label="组票方式">
        <button type="button" aria-pressed={!retained} className={retained ? '' : 'active'} onClick={() => onChange(false)}>独立组票</button>
        <button type="button" aria-pressed={retained} className={retained ? 'active' : ''} onClick={() => onChange(true)}>保留低档组合</button>
      </div>}
    </div>
    <div aria-live="polite">
      <p className={all ? 'tier-complete' : 'tier-warning'}>保留 {kept}/{tier.count} 注（{Math.round(100 * kept / tier.count)}%） · 相比 {money(tier.cost)} 独立方案</p>
      {plan.structure.zones.map((z, i) => tier.zones[i] && changes(game, tier.zones[i], z))}
      {!all && !other && original.retention && <p>同成本下未找到能完整保留的合法规格。{gap >= 0
        ? '本档' + plan.structure.zones[gap].label + '每注需 ' + plan.structure.zones[gap].fixed.length + ' 个胆码，低档只有 ' + tier.zones[gap].fixed.length + ' 个固定胆码。'
        : smaller.length > 0 && '本档' + smaller.join('、') + '可选个数少于低档，无法容纳原号码。'}</p>}
      {!all && !original.retention && original.role === 'primary' && <p>本期只冻结了独立组票。</p>}
      {all && !other && original.retention && <p>独立方案已保留全部原注，两种方式共用这一组票。</p>}
      {tier.settlement && result && <p>低档净额 {net(tier.settlement.prize, tier.cost)} · 本档净额 {net(result.prize, plan.cost)}</p>}
      {!!lost.length && <details className="tier-lost">
        <summary><ChevronDown size={15} />未保留的中奖注 {lost.length} 注 · 奖金 {money(lost.some(x => x.outcome.prize == null)
          ? null : lost.reduce((sum, x) => sum + (x.outcome.prize ?? 0), 0))}</summary>
        {lost.map(({ ticket, outcome }, i) => <p key={i}>
          <b>{ticket.main.map(n => pad(n, game)).join(' ')}{ticket.extra.length ? ' + ' + ticket.extra.map(n => pad(n, game)).join(' ') : ''}</b>
          <span>{outcome.grade} · {money(outcome.prize)}</span>
        </p>)}
      </details>}
    </div>
  </section>
}

export function TierReview({ comparison, showPositive }: { comparison: Comparison; showPositive: boolean }) {
  const tested = comparison.rows.map(row => row.results[0]).filter(v => v.retention)
  if (!tested.length || comparison.mixedVersions) return null
  const independent: ComparisonValue[] = []
  const retained: ComparisonValue[] = []
  let total = 0, kept = 0, incompatible = 0
  for (const v of tested) {
    const pair = v.retention
    if (!pair) continue
    const other = pair.alternative ?? (pair.kept === pair.lowerCount ? v : undefined)
    if (!other) { incompatible++; continue }
    if (v.prize == null || other.prize == null || v.cost !== other.cost) continue
    independent.push(v)
    retained.push(other)
    total += pair.lowerCount
    kept += pair.kept
  }
  const count = (condition: (value: ComparisonValue, i: number) => boolean) =>
    (values: ComparisonValue[]) => values.filter(condition).length + ' 期'
  const metric = (label: string, read: (values: ComparisonValue[]) => string) =>
    <tr><th scope="row">{label}</th><td>{read(independent)}</td><td>{read(retained)}</td></tr>
  return <section className="panel comparison-summary" aria-label="主策略组票对照">
    <PanelHeading title="主策略 · 独立组票与保留低档组合" meta={(comparison.historical ? '历史回放' : '真实冻结') +
      ' · ' + tested.length + ' 期核对，' + independent.length + ' 期可同成本比较'} />
    {!!total && <div className="table-wrap" tabIndex={0} role="region" aria-label="相同成本对照">
      <table className="comparison-table tier-table">
        <thead><tr><th>同成本对照</th><th>独立组票</th><th>保留低档组合</th></tr></thead>
        <tbody>
          <tr><th scope="row">保留低档原注</th><td>{kept}/{total} 注</td><td>{total}/{total} 注</td></tr>
          {metric('见奖', count(v => v.wins > 0))}
          {showPositive && metric('正向命中奖', count(v => v.positiveWins > 0))}
          {metric('低档中、本档未中', count((v, i) => !!independent[i].lowerWins && !v.wins))}
          {metric('回本', count(v => v.prize != null && v.prize >= v.cost))}
          {metric('累计净额', rows => money(rows.reduce((sum, v) => sum + (v.prize ?? 0) - v.cost, 0)))}
        </tbody>
      </table>
    </div>}
    <p className="hint">{incompatible === tested.length ? '所选期次均无法在本档成本内完整保留低档组合，可在逐期明细查看号码变化。' :
      '仅比较奖额齐全、可完整保留的期次。已全部保留时两组共用原票。其余统计按独立组票计算。' +
      (showPositive ? '正向命中奖不含零命奖。' : '')}</p>
  </section>
}
