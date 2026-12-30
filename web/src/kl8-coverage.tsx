import { useState } from 'react'
import { ChevronDown } from 'lucide-react'
import { money, useRemote } from './shared'
import type { Plan, TicketStructure } from './types'

type Choice = {
  form: 'multiple' | 'dantuo'
  cost: number
  preset: boolean
  fixed: number
  pool: number
  mean: number
  atLeast: number
  full: number
  positiveOnMiss: number | null
}
type Comparison = {
  current: Choice
  sameForm: Choice | null
  otherForm: Choice | null
  threshold: number
  compared: number
}

function rate(value: number) {
  // For pick 1 with 60 numbers the one losing draw is lost to f64 rounding.
  if (value >= 0.99995) return '>99.99%'
  return (value * 100).toFixed(value < 0.0001 ? 5 : 2) + '%'
}

function shape(item: Choice) {
  return item.fixed ? '胆拖 ' + item.fixed + ' 胆 ' + item.pool + ' 拖' : '复式 ' + item.pool + ' 码'
}

export function Kl8Coverage({ plan, zone, params, apply }: {
  plan: Plan
  zone: TicketStructure['zones'][number]
  params: URLSearchParams
  apply: (changes: Record<string, string | number | undefined>) => void
}) {
  const width = zone.fixed.length + zone.take
  const goal = Number(params.get('hitGoal'))
  const [target, setTarget] = useState(Number.isInteger(goal) && goal >= 0 && goal <= width ? goal : 0)
  const [amount, setAmount] = useState(params.get('maxYuan') ?? String(plan.cost / 100))
  const valid = /^\d{1,4}$/.test(amount) && Number(amount) > 0 && Number(amount) <= 1000
  const ceiling = Number(amount) * 100
  const query = new URLSearchParams({
    form: plan.form, play: plan.play, sizes: zone.fixed.length + ':' + zone.pool.length,
    ceiling: String(ceiling), target: String(target),
  })
  const { data, error, loading } = useRemote<Comparison>(valid ? '/api/preview/kl8-coverage?' + query : null, '', { cacheSize: 12 })
  const best = data?.otherForm ?? data?.sameForm
  const status = !valid ? '请输入 1 至 1,000 元的整数上限。'
    : loading ? '正在比较可用规格…'
    : !data ? error ?? '暂时无法比较。'
    : !data.compared ? '此上限内没有可完整展开的复式或胆拖。'
    : best ? shape(best) + ' · ' + money(best.cost) + ' · ' + (target ? '达标 ' + rate(best.atLeast) : '均值 ' + best.mean.toFixed(3) + ' 个')
    : '当前规格已达到上限内最高' + (target ? '达标概率' : '理论均值')

  function show(item: Choice) {
    apply({
      form: item.form, cost: item.preset ? item.cost : undefined,
      custom: item.preset ? undefined : 1, sizes: item.preset ? undefined : item.fixed + ':' + item.pool,
      hitGoal: target, maxYuan: amount,
    })
  }

  return <details className="ticket-coverage kl8-coverage" open={params.has('hitGoal')}>
    <summary><strong>单注命中优化</strong><span>{status}</span><ChevronDown size={16} /></summary>
    <div className="coverage-controls">
      <label>优化目标<select aria-label="优化目标" value={target} onChange={event => setTarget(Number(event.target.value))}>
        <option value={0}>最高命中均值</option>
        {Array.from({ length: width }, (_, i) => <option key={i} value={i + 1}>至少中 {i + 1} 个</option>)}
      </select></label>
      <label>单票上限（元）<input type="number" inputMode="numeric" min="1" max="1000" step="1" value={amount}
        aria-label="单票上限（元）" aria-invalid={!valid} onChange={event => setAmount(event.target.value)} /></label>
    </div>
    {data && data.compared > 0 && <>
      <p>同玩法共比较 {data.compared} 种完整票。{target ? '按至少一注达到目标的概率排序' : '按每票命中最多一注的平均命中数排序'}，并列时优先低成本。</p>
      {[data.current, data.sameForm, data.otherForm].map((item, index) => item && <div key={index} className="coverage-result">
        <div>
          <strong>{index === 0 ? '当前' : index === 1 ? '同票型' : '换票型'} · {shape(item)} · {money(item.cost)}</strong>
          {index === 0 ? item.cost > ceiling && <span>超出所填上限</span>
            : <button type="button" className="text-button" onClick={() => show(item)}>
              查看{item.form === 'multiple' ? '复式' : '胆拖'}方案
            </button>}
        </div>
        <div>
          <span>均值 <b>{item.mean.toFixed(3)}</b> 个</span>
          <span>至少中 {data.threshold} 个 <b>{rate(item.atLeast)}</b></span>
          {data.threshold !== width && <span>全中 <b>{rate(item.full)}</b></span>}
          {item.positiveOnMiss != null && <span>胆码全未中时正向中奖 <b>{rate(item.positiveOnMiss)}</b></span>}
        </div>
        {index > 0 && <div className="coverage-tradeoff">
          {item.full < data.current.full && <span>全中概率低于当前方案</span>}
          {item.mean < data.current.mean && <span>平均命中数低于当前方案</span>}
          {item.cost > plan.cost && <span>比当前方案多 {money(item.cost - plan.cost)}</span>}
        </div>}
      </div>)}
      <p>正向中奖不含零命奖。命中更多不保证回本。查看方案只切换预览，未用额度不补单式。</p>
    </>}
  </details>
}
