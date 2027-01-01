import { ArrowRight, ChevronDown } from 'lucide-react'
import { hasProgressiveBankers, money, pad, PanelHeading } from './shared'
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

// v1 froze the independent plan first. v2 put the cumulative plan first.
export function selectAlternative(plan: Plan | undefined, grow: boolean) {
  return !!plan?.retention?.alternative && (plan.retention.independentKept != null) !== grow
}

export function TierPanel({ game, tier: base, original, retained, onChange, result }: {
  game: Game; tier?: Tier; original: Plan; retained: boolean; onChange?: (value: boolean) => void; result?: PlanResult
}) {
  const other = original.retention?.alternative
  const progressive = original.retention?.independentKept != null
  const alternate = selectAlternative(original, retained)
  const plan = alternate && other ? other : original
  const tier = alternate && base?.independent ? base.independent : base
  if (!tier || !plan.structure) return null
  const legacyRetained = !progressive && alternate
  const kept = legacyRetained ? tier.count : tier.kept
  const lost = legacyRetained ? [] : tier.settlement?.lost ?? []
  const all = kept === tier.count
  const progressiveKl8 = hasProgressiveBankers(plan.version)
  const lower = tier.settlement
  const multiple = plan.cost / tier.cost
  const extra = plan.tickets.length - tier.count
  return <section className="tier-panel" aria-label="相邻成本档对比">
    <div className="tier-head">
      <strong>{tier.count} 注 <ArrowRight size={14} /> {plan.tickets.length} 注 <span>成本增加 {money(plan.cost - tier.cost)}</span></strong>
      {other && onChange && <div className="segmented" role="group" aria-label="组票方式">
        <button type="button" aria-pressed={retained} className={retained ? 'active' : ''} onClick={() => onChange(true)}>{progressive ? '逐档加码' : '保留低档组合'}</button>
        <button type="button" aria-pressed={!retained} className={retained ? '' : 'active'} onClick={() => onChange(false)}>独立对照</button>
      </div>}
    </div>
    <div aria-live="polite">
      {original.retention
        ? <p className={all ? 'tier-complete' : 'tier-warning'}>保留 {kept}/{tier.count} 注（{Math.round(100 * kept / tier.count)}%） · {all ? '新增 ' + extra + ' 注不同组合' : '未完整保留 ' + money(tier.cost) + ' 档'}</p>
        : progressiveKl8 ? <p className={all ? 'tier-complete' : 'tier-warning'}>与 {money(tier.cost)} 档相比，保留 {kept}/{tier.count} 注，新增 {plan.tickets.length - kept} 注。{!all && '请核对胆码数与号码池大小。'}</p>
        : <p>各档独立组票。与 {money(tier.cost)} 档有 {kept} 注相同，本档另有 {plan.tickets.length - kept} 注不同组合。</p>}
      {plan.baseCount ? <p>本档需要分票。请分别核对原号码组和另列单式。</p> :
        !tier.lowerSplit && plan.structure.zones.map((z, i) => tier.zones[i] && changes(game, tier.zones[i], z))}
      {!all && progressive && <p>独立对照会更换原注，仅用于比较。</p>}
      {lower && result && <>
        <p>中奖 {lower.wins} → {result.wins} 注 · 奖金 {money(lower.prize)} → {money(result.prize)}</p>
        <p>低档净额 {net(lower.prize, tier.cost)} · 本档净额 {net(result.prize, plan.cost)}</p>
        {all && <p>新增 {extra} 注中有 {result.wins - lower.wins} 注见奖，新增奖金 {money(lower.prize == null || result.prize == null ? null : result.prize - lower.prize)}。</p>}
      </>}
      {all && progressive && <details className="tier-note">
        <summary><ChevronDown size={14} />新增组合和原票加倍有什么区别？</summary>
        <p>新增组合扩大覆盖，原票中奖时新增注仍可能全部落空。原票加倍只放大同一结果的奖金和成本，中奖机会不变。</p>
        {Number.isInteger(multiple) && <p>同成本模拟 · 原 {tier.count} 注 × {multiple} 倍，仍只有 {tier.count} 种组合{lower && lower.prize != null && '，本期模拟奖金 ' + money(lower.prize * multiple)}。</p>}
      </details>}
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
  if (!tested.length || new Set(tested.map(v => v.version + '/' + v.cost)).size > 1) return null
  const differences: number[] = []
  const lowerWins: number[] = []
  const independent: ComparisonValue[] = []
  const retained: ComparisonValue[] = []
  let total = 0, kept = 0, incompatible = 0
  for (const v of tested) {
    const pair = v.retention
    if (!pair) continue
    const other = pair.alternative ?? (pair.kept === pair.lowerCount ? v : undefined)
    if (!other) { incompatible++; continue }
    if (v.prize == null || other.prize == null || v.cost !== other.cost) continue
    if (v.lowerWins == null) continue
    lowerWins.push(v.lowerWins)
    const progressive = pair.independentKept != null
    if (v.lowerPrize != null) differences.push(v.lowerPrize + (v.ticketCount - pair.lowerCount) * v.cost / v.ticketCount)
    independent.push(progressive ? other : v)
    retained.push(progressive ? v : other)
    total += pair.lowerCount
    kept += pair.independentKept ?? pair.kept
  }
  const progressive = tested[0].retention?.independentKept != null
  const count = (condition: (value: ComparisonValue, i: number) => boolean) =>
    (values: ComparisonValue[]) => values.filter(condition).length + ' 期'
  const metric = (label: string, read: (values: ComparisonValue[]) => string) =>
    <tr><th scope="row">{label}</th><td>{read(retained)}</td><td>{read(independent)}</td></tr>
  return <section className="panel comparison-summary" aria-label="主策略组票对照">
    <PanelHeading title={progressive ? '主策略 · 加码后多中了吗' : '主策略 · 同成本对照'} meta={(comparison.historical ? '历史回放' : '真实冻结') +
      ' · ' + tested.length + ' 期核对，' + independent.length + ' 期可同成本比较'} />
    {!!total && <div className="table-wrap" tabIndex={0} role="region" aria-label="相同成本对照">
      <table className="comparison-table tier-table">
        <thead><tr><th>同成本对照</th><th>{progressive ? '逐档加码' : '保留低档'}</th><th>独立对照</th></tr></thead>
        <tbody>
          <tr><th scope="row">保留低档原注</th><td>{total}/{total} 注</td><td>{kept}/{total} 注</td></tr>
          {metric('见奖', count(v => v.wins > 0))}
          {showPositive && metric('正向命中奖', count(v => v.positiveWins > 0))}
          {metric('低档未中、本档中', count((v, i) => !lowerWins[i] && v.wins > 0))}
          {metric('低档中、本档多中', count((v, i) => lowerWins[i] > 0 && v.wins > lowerWins[i]))}
          {metric('低档中、注数持平', count((v, i) => lowerWins[i] > 0 && v.wins === lowerWins[i]))}
          {metric('低档中、本档少中', count((v, i) => v.wins > 0 && v.wins < lowerWins[i]))}
          {metric('低档中、本档未中', count((v, i) => lowerWins[i] > 0 && !v.wins))}
          {differences.length === independent.length && metric('增奖覆盖差额', count((v, i) => v.prize != null && v.prize >= differences[i]))}
          {metric('整组回本', count(v => v.prize != null && v.prize >= v.cost))}
          {metric('累计净额', rows => money(rows.reduce((sum, v) => sum + (v.prize ?? 0) - v.cost, 0)))}
        </tbody>
      </table>
    </div>}
    <p className="hint">{progressive ? '按中奖注数与上一档比较。增奖覆盖差额指奖金增量至少抵消新增成本。只统计同成本两组奖额齐全的期次。' + (showPositive ? '见奖包含零命奖。' : '') :
      incompatible === tested.length ? '所选期次均无法在本档成本内完整保留低档组合，可在逐期明细查看号码变化。' :
      '仅比较奖额齐全、可完整保留的期次。已全部保留时两组共用原票。其余统计按独立组票计算。' +
      (showPositive ? '正向命中奖不含零命奖。' : '')}</p>
  </section>
}
