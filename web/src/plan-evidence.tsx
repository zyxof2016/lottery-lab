import { useState } from 'react'
import { TrialEvidence } from './banker-trial'
import { ChevronDown, ExternalLink, FileText, ScanSearch } from 'lucide-react'
import { games, money, pad, PanelHeading } from './shared'
import type { Diagnosis, Draw, Game, Outcome, Plan, PlanResult, PrizeGuide, Ticket, TicketStructure } from './types'

export function PlanEvidence({ game, plan, inputIssue, fallbackOrder }: {
  game: Game; plan: Plan; inputIssue?: string; fallbackOrder?: string[]
}) {
  const trace = plan.trace
  const order = trace.selectionOrder?.length ? trace.selectionOrder : fallbackOrder
  return <section className="panel info-panel plan-evidence">
    <PanelHeading title="推荐理由与排序" action={<span className="feature-icon"><FileText size={18} /></span>} />
    <TrialEvidence game={game} plan={plan} />
    <ul className="explanation-list">{plan.reasons.map((line, index) => <li key={index}>{line}</li>)}</ul>
    {!!order?.length && <div className="strategy-order">
      <h3>从候选到入选</h3>
      <ol>{order.map((step, i) => <li key={i}>{step}</li>)}</ol>
    </div>}
    <RankedCandidates key={plan.version + '/' + plan.role + '/' + (inputIssue || '')} plan={plan} />
    {!!trace.poolEvidence?.length && <details className="ranking">
      <summary>查看各区号码来源 <ChevronDown size={15} /></summary>
      <div className="table-wrap"><table><thead><tr><th>区位</th><th>号码</th><th>用途</th><th>首个入选依据</th></tr></thead>
        <tbody>{trace.poolEvidence.flatMap(zone => zone.picks.map((pick, i) => <tr key={zone.label + '/' + i}>
          <td>{zone.label}</td><td>{pad(pick.number, game)}</td>
          <td>{pick.banker ? '胆码' : zone.picks.some(row => row.banker) ? '拖码' : '号码'}</td><td>{pick.source}</td>
        </tr>))}</tbody>
      </table></div>
    </details>}
    <dl className="key-values">
      <div><dt>策略版本</dt><dd><details className="version-note"><summary>查看版本号</summary>{plan.version}</details></dd></div>
      {inputIssue && <div><dt>开奖样本截止</dt><dd>第 {inputIssue} 期</dd></div>}
      {trace.sampleSize != null && <div><dt>排序使用样本</dt><dd>{trace.sampleSize} 期</dd></div>}
      {trace.candidateCount != null && <div><dt>候选总数</dt><dd>{trace.candidateCount.toLocaleString('zh-CN')}</dd></div>}
      {trace.referenceSum != null && <div><dt>参考和值</dt><dd>{trace.referenceSum}</dd></div>}
    </dl>
  </section>
}

function RankedCandidates({ plan }: { plan: Plan }) {
  const [query, setQuery] = useState('')
  const [position, setPosition] = useState(0)
  const trace = plan.trace
  if (trace.mainRanks?.length) {
    const selected = new Set(plan.tickets.flatMap(ticket => ticket.main))
    const scored = trace.mainRanks[0].score != null
    const voting = trace.mainRanks[0].votes != null
    return <details className="ranking">
      <summary>{voting ? '查看红球投票与排名' : scored ? '查看红球加权排名' : '查看红球频次排名'} <ChevronDown size={15} /></summary>
      <div className="table-wrap"><table><thead><tr><th>排名</th><th>红球</th><th>{scored ? '近30期次数' : '出现次数'}</th>
        {voting && <th>得票</th>}{scored && <th>得分</th>}<th>入池</th><th>票组覆盖</th></tr></thead>
        <tbody>{trace.mainRanks.map(row => <tr key={row.number}>
          <td>{row.rank}</td><td>{pad(row.number, 'ssq')}</td><td>{row.occurrences}</td>
          {voting && <td>{row.votes}</td>}{scored && <td>{row.score}</td>}
          <td>{row.rank <= (trace.mainCutoff ?? 0) ? '是' : '—'}</td><td>{selected.has(row.number) ? '是' : '—'}</td>
        </tr>)}</tbody>
      </table></div>
    </details>
  }
  if (trace.positionScores?.length) {
    const labels = games.pl5.positions
    return <details className="ranking">
      <summary>查看各位置数字排名 <ChevronDown size={15} /></summary>
      <label className="rank-control"><span>位置</span><select aria-label="排名位置" value={position} onChange={event => setPosition(Number(event.target.value))}>
        {labels.map((label, index) => <option key={label} value={index}>{label}</option>)}
      </select></label>
      <div className="table-wrap"><table><thead><tr><th>排名</th><th>数字</th><th>{plan.role === 'challenger' ? '遗漏计分' : '出现次数'}</th><th>同位入选注数</th></tr></thead>
        <tbody>{trace.positionScores[position]?.map((row, i) => <tr key={row.digit}>
          <td>{i + 1}</td><td>{row.digit}</td><td>{row.score}</td><td>{plan.tickets.filter(ticket => ticket.main[position] === row.digit).length}</td>
        </tr>)}</tbody>
      </table></div>
    </details>
  }
  if (!trace.rankedCodes?.length) return null
  const text = query.normalize('NFKC').trim()
  const grouped = plan.play === 'group3' || plan.play === 'group6'
  const search = grouped && text.length === 3 ? [...text].sort().join('') : text
  const selected = new Set(plan.tickets.map(ticket => ticket.main.join('')))
  const reference = trace.referenceSum
  const bonus = trace.digitScores?.some(row => row.sumBonus > 0)
  const rows = trace.rankedCodes.map((code, index) => ({ code, index }))
    .filter(row => !search || row.code.startsWith(search))
  return <details className="ranking">
    <summary>查看组合基础排名 <ChevronDown size={15} /></summary>
    <label className="rank-control"><span>查组合</span><input type="search" inputMode="numeric" maxLength={3}
      value={query} onChange={event => setQuery(event.target.value)} placeholder="输入 3 位数字" /></label>
    {rows.length > 16 && <p className="rank-limit">显示前 16 项。输入完整组合可查任一名次。</p>}
    {rows.length ? <div className="table-wrap"><table><thead><tr><th>排名</th><th>组合</th>
      {trace.digitScores?.length ? bonus ? <><th>频次和</th><th>和值加分</th><th>总分</th></> : <th>得分</th> :
        reference != null && <><th>和值距离</th><th>跨度</th></>}
      <th>入选</th></tr></thead>
      <tbody>{rows.slice(0, 16).map(({ code, index }) => {
        const score = trace.digitScores?.[index]
        const digits = [...code].map(Number)
        return <tr key={code}><td>{index + 1}</td><td>{code}</td>
          {score ? bonus ? <><td>{score.digitFrequency}</td><td>{score.sumBonus}</td><td>{score.digitFrequency + score.sumBonus}</td></> : <td>{score.digitFrequency}</td> :
            reference != null && <><td>{Math.abs(digits.reduce((a, b) => a + b, 0) - reference)}</td><td>{Math.max(...digits) - Math.min(...digits)}</td></>}
          <td>{selected.has(code) ? '是' : '—'}</td></tr>
      })}</tbody>
    </table></div> : <p className="hint">这个组合不在该玩法的合法候选中。</p>}
  </details>
}

export function DiagnosisPanel({ game, plan, result, diagnoses, guide }: { game: Game; plan?: Plan; result: PlanResult; diagnoses?: Diagnosis[] | null; guide?: PrizeGuide }) {
  const rows = diagnoses ?? result.diagnoses
  const separateExtra = game === 'qlc' || Boolean(games[game].extraCount)
  const kl8Zone = game === 'kl8' && !plan?.baseCount ? plan?.structure?.zones[0] : undefined
  const zeroHits = game === 'kl8' ? result.outcomes.filter(item => item.main === 0 && item.grade).length : 0
  return <section className="panel diagnose">
    <PanelHeading title="命中与未命中原因" action={<span className="feature-icon"><ScanSearch size={18} /></span>} />
    <div className="stats-strip">
      <div><span>中奖注数</span><strong>{result.wins} 注</strong>{zeroHits > 0 && <small>含零命奖 {zeroHits} 注</small>}</div>
      <div><span>{separateExtra ? '单注命中（主区优先）' : '单注最多命中'}</span><strong>{result.bestMain}{separateExtra ? '＋' + result.bestExtra : ' 个'}</strong>{kl8Zone && <small>号码池命中 {result.coveredMain}/{kl8Zone.fixed.length + kl8Zone.pool.length}</small>}</div>
      <div><span>模拟净额</span><strong>{result.prize == null ? '待公布' : money(result.prize - result.cost)}</strong></div>
    </div>
    {result.bankerTrial && <p className="hint">多轮对照{result.bankerTrial.changed ? '换胆后' : '保留原胆，'}命中 {result.bankerTrial.bankers.hits}/{result.bankerTrial.bankers.total} 胆，{result.bankerTrial.wins} 注见奖。仅作对照，未计入主策略结算。</p>}
    {kl8Zone && result.coveredMain > result.bestMain && <p className="hint">
      整票覆盖 {result.coveredMain} 个开奖号，单注最多命中 {result.bestMain} 个。
      {kl8Zone.fixed.length ? '每注须保留 ' + kl8Zone.fixed.length + ' 个胆码，最多容纳 ' + kl8Zone.take + ' 个拖码。'
        : '每注最多容纳 ' + kl8Zone.take + ' 个号码。'}
    </p>}
    {rows.length ? <ul className="diagnosis-list">{rows.map((row, i) =>
      <li key={i}><strong>{row.stage}</strong><span>{row.detail}</span></li>)}</ul> :
      <p className="hint">{result.wins ? '已命中目标组合，可展开每注核对号码及奖级。' : '可展开每注核对命中号码和差的位置。'}</p>}
    {!!guide?.tiers.length && <details className="ranking">
      <summary>查看本期奖级条件 <ChevronDown size={15} /></summary>
      <div className="table-wrap"><table className="award-conditions"><thead><tr><th>奖级</th><th>需要命中</th></tr></thead>
        <tbody>{guide.tiers.map(tier => <tr key={tier.label}><td>{tier.label}</td><td>{tier.condition}</td></tr>)}</tbody>
      </table></div>
      <a className="text-button award-source" href={guide.source} target="_blank" rel="noreferrer">官方规则 <ExternalLink size={14} /></a>
    </details>}
  </section>
}

function compareNumbers(winning: number[], actual: number[]) {
  const remaining = [...actual]
  const hit: number[] = []
  const missed: number[] = []
  for (const number of winning) {
    const index = remaining.indexOf(number)
    if (index < 0) missed.push(number)
    else {
      hit.push(number)
      remaining.splice(index, 1)
    }
  }
  return { hit, missed }
}

export function ExpandedSelection({ game, structure, ticket }: { game: Game; structure: TicketStructure; ticket: Ticket }) {
  const digits = [...ticket.main, ...ticket.extra]
  const format = (numbers: number[]) => numbers.map(n => pad(n, game)).join('、')
  return <dl className="ticket-check">
    {structure.zones.map((zone, index) => {
      const values = structure.kind === 'positions' ? [digits[index]] : index === 0 ? ticket.main : ticket.extra
      const fromPool = values.filter(n => zone.pool.includes(n))
      return <div key={zone.label}>
        <dt>{zone.label}</dt>
        <dd>{zone.fixed.length ? '保留胆码 ' + format(zone.fixed) : '本注取号 ' + format(values)}
          {!!zone.fixed.length && !!fromPool.length && ' · 本注取拖码 ' + format(fromPool)}</dd>
      </div>
    })}
  </dl>
}

export function TicketCheck({ game, ticket, draw, outcome, grouped }: {
  game: Game; ticket: Ticket; draw: Draw; outcome: Outcome; grouped: boolean
}) {
  const positions = games[game].positions
  const labels = games[game].zones
  const formatted = (values: number[]) => values.length ? values.map(n => pad(n, game)).join('、') : '无'
  const rows = positions.length && !grouped
    ? positions.map((label, i) => ({ label, description: '票面 ' + ticket.main[i] + '，开奖 ' + draw.main[i], hit: ticket.main[i] === draw.main[i] }))
    : []
  const match = compareNumbers(game === 'kl8' ? ticket.main : draw.main, game === 'kl8' ? draw.main : ticket.main)
  const extra = compareNumbers(draw.extra, ticket.extra)
  const extraLabel = labels.find(([key]) => key === 'extra')?.[1]
  return <dl className="ticket-check">
    {rows.length ? rows.map(row => <div key={row.label}><dt>{row.label}</dt><dd>{row.description}<b className={row.hit ? 'match' : 'miss'}>{row.hit ? '命中' : '未中'}</b></dd></div>) :
      <div><dt>{grouped ? '按数字和重号次数' : labels[0][1]}</dt>
        <dd>命中（{outcome.main} 个）{formatted(match.hit)} · {game === 'kl8' ? '未开出的选号' : '缺少的开奖数字'} {formatted(match.missed)}</dd></div>}
    {!!extraLabel && <div><dt>{extraLabel}</dt><dd>命中（{outcome.extra} 个）{formatted(extra.hit)} · 缺少 {formatted(extra.missed)}</dd></div>}
    {draw.special != null && <div><dt>特别号码</dt><dd>{pad(draw.special, game)}<b className={outcome.extra ? 'match' : 'miss'}>{outcome.extra ? '命中' : '未中'}</b></dd></div>}
  </dl>
}
