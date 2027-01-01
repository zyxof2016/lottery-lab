import { useState } from 'react'
import { ChevronDown, Info } from 'lucide-react'
import { pad, PanelHeading } from './shared'
import type { Comparison, Game, Plan, TicketStructure, TrialZone } from './types'

export function TrialEvidence({ game, plan }: { game: Game; plan: Plan }) {
  const trial = plan.trace.bankerTrial
  const structure = plan.structure
  if (!trial || !structure) return null
  return <div className="trial-evidence">
    <h3>多轮选胆对照 <small>仅供验证</small></h3>
    {trial.zones.map(zone => <ZoneEvidence key={zone.index} game={game} zone={zone} progressive={trial.version === 'kl8-progressive-vote-v1'} original={structure.zones[zone.index]} />)}
    <p>同池同价，仅调整胆拖分配。主策略票面和记账保持原样。</p>
  </div>
}

function ZoneEvidence({ game, zone, original, progressive }: { game: Game; zone: TrialZone; progressive: boolean; original: TicketStructure['zones'][number] }) {
  const [method, setMethod] = useState(0)
  const model = zone.models[method]
  const numbers = (values: number[]) => values.map(n => pad(n, game)).join(' ')
  const changed = zone.fixed.some(n => !original.fixed.includes(n))
  return <div className="trial-zone">
    <strong>{original.label} · {changed ? '换胆' : '保留原胆'}</strong>
    <div>主策略 <b>{numbers(original.fixed)}</b></div>
    <div>多轮对照 <b>{numbers(zone.fixed)}</b></div>
    <details>
      <summary>查看 30 轮测算与得分 <ChevronDown size={15} /></summary>
      {progressive && <p>按胆数逐位测算，本轮取共用顺序前 {zone.ranking.length} 个候选。{zone.locked?.length ? '沿用较少胆数的对照胆码 ' + numbers(zone.locked) + '，只补一胆。' : '每种方法先选第一胆。'}</p>}
      <p>用此前 480 期数据。每种方法至少 3 个窗口选中同一号码才累加权重，6 轮选胆均相同的方法只计第一种。拖码需至少两种方法支持才能升为胆码，同分沿用主策略顺序。{game === 'kl8' && '保留重号上限及初选跳号限制。'}</p>
      <div className="table-wrap"><table aria-label={original.label + '多轮得分'}>
        <thead><tr><th>号码</th><th>支持方法</th><th>得分</th><th>对照</th></tr></thead>
        <tbody>{zone.ranking.map(pick => <tr key={pick.number}>
          <td>{pad(pick.number, game)}</td><td>{pick.support} 种</td><td>{pick.points}</td><td>{zone.locked?.includes(pick.number) ? '原胆' : zone.fixed.includes(pick.number) ? '胆' : '拖'}</td>
        </tr>)}</tbody>
      </table></div>
      <label className="rank-control">测算方法
        <select value={method} onChange={event => setMethod(Number(event.target.value))}>
          {zone.models.map((m, i) => <option key={m.name} value={i}>{m.name}{!m.counted && ' · 重复未计'}</option>)}
        </select>
      </label>
      <div className="table-wrap"><table aria-label={original.label + '各窗口选胆'}>
        <thead><tr><th>窗口</th><th>权重</th><th>选中号码</th></tr></thead>
        <tbody>{model.rounds.map(r => <tr key={r.window}><td>{r.window} 期</td><td>{r.weight}</td><td>{numbers(r.fixed)}</td></tr>)}</tbody>
      </table></div>
      <p>在此前两段各 60 期中，逐期按全区排名取同样数量的胆。每段命中数超过均匀随机期望，权重就从基础值 1 增加 1。得分不代表中奖概率。</p>
    </details>
  </div>
}

export function TrialComparison({ rows, zeroPrize }: { rows: Comparison['rows']; zeroPrize: boolean }) {
  const primary = rows.flatMap(row => {
    const p = row.results.find(item => item.role === 'primary')
    const trial = p?.bankerTrial
    if (!p?.bankers || !trial || !trial.bankers.total || trial.bankers.total !== p.bankers.total) return []
    return [{ issue: row.issue, version: p.version, cost: p.cost, trial, main: { bankers: p.bankers, wins: p.wins, positiveWins: p.positiveWins } }]
  })
  const latest = primary.at(-1)
  if (!latest) return null
  const paired = primary.filter(p => p.version === latest.version && p.cost === latest.cost && p.trial.version === latest.trial.version)
  const changed = paired.filter(p => p.trial.changed)
  const split = Math.floor(paired.length / 2)
  const section = (label: string, values: typeof paired) => {
    const total = values.reduce((sum, row) => sum + row.main.bankers.total, 0)
    return (['main', 'trial'] as const).map(key => {
      const results = values.map(row => row[key])
      const hits = results.reduce((sum, item) => sum + item.bankers.hits, 0)
      return <tr key={key}>
        <th scope="row">{label} · {key === 'main' ? '主策略' : '多轮对照'}<small>{values.length} 期</small></th>
        <td>{(100 * hits / total).toFixed(2)}%<small>{hits} / {total} 个</small></td>
        <td>{results.filter(item => item.bankers.hits === item.bankers.total).length} 期</td>
        <td>{results.filter(item => item.bankers.hits > 0).length} 期</td>
        <td>{results.filter(item => item.wins > 0).length} 期</td>
        {zeroPrize && <td>{results.filter(item => item.positiveWins > 0).length} 期</td>}
      </tr>
    })
  }
  return <section className="panel comparison-summary trial-comparison" aria-label="多轮选胆对照">
    <PanelHeading title="多轮选胆对照" meta={paired[0].issue + ' 至 ' + latest.issue + ' · 同池同价 ' + paired.length + ' 期 · 换胆 ' + changed.length + ' 期'} />
    <div className="table-wrap" tabIndex={0} role="region" aria-label="多轮选胆命中统计">
      <table className="validation-table">
        <thead><tr><th>样本与策略</th><th>单胆命中率</th><th>全中</th><th>至少一胆</th><th>见奖</th>{zeroPrize && <th>正向命中奖</th>}</tr></thead>
        <tbody>
          {section('全部', paired)}
          {split > 0 && section('前段', paired.slice(0, split))}
          {split > 0 && section('后段', paired.slice(split))}
          {changed.length > 0 && changed.length < paired.length && section('仅换胆', changed)}
        </tbody>
      </table>
    </div>
    <div className="hint"><Info size={16} /><span>按时间分段，保留相同版本和成本的配对期次，含奖额待公布期。
      {changed.length > 0 && changed.length < paired.length && '「仅换胆」是全部样本的子集。'}
      {paired.length < rows.length && '另有 ' + (rows.length - paired.length) + ' 期缺少同版本配对。'}
      多轮结果单独统计，未计入主策略。历史表现不代表下期概率。</span></div>
  </section>
}
