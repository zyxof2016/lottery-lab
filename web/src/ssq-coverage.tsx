import { useState } from 'react'
import { ChevronDown } from 'lucide-react'
import { money } from './shared'
import type { Plan, SsqChoice } from './types'

function rate(value: number) {
  return (value * 100).toFixed(value < 0.01 ? 4 : 2) + '%'
}

function shape(choice: SsqChoice) {
  const red = choice.fixed ? choice.fixed + ' 胆 ' + choice.pool + ' 拖' : choice.pool + ' 红'
  return red + ' + ' + choice.blues + ' 蓝'
}

const goals = [
  ['allBankers', '胆码全中优先'],
  ['fourRed', '4 红及以上优先'],
  ['regularWin', '常规见奖优先'],
] as const

export function SsqCoverage({ plan, choices, scope, apply }: {
  plan: Plan; choices: SsqChoice[]; scope: string | null
  apply: (changes: Record<string, string | number | undefined>) => void
}) {
  const [same, setSame] = useState(scope === 'same')
  const zones = plan.structure?.zones
  if (!zones) return null
  const current = choices.find(c => c.form === plan.form && c.fixed === zones[0].fixed.length &&
    c.pool === zones[0].pool.length && c.blues === zones[1].pool.length)
  if (!current) return null
  // Stable ties favor the current ticket, then the current form. Never compare
  // a ticket with zero bankers on the probability of all bankers hitting.
  const candidates = [current, ...choices.filter(c => c !== current && c.form === plan.form)]
  if (!same) candidates.push(...choices.filter(c => c.form !== plan.form))
  const rows = new Map<SsqChoice, string[]>([[current, []]])
  for (const [metric, label] of goals) {
    let best: SsqChoice | undefined
    for (const choice of candidates) {
      if ((choice[metric] ?? -1) > (best?.[metric] ?? -1)) best = choice
    }
    if (best) rows.set(best, [...(rows.get(best) ?? []), label])
  }

  function show(choice: SsqChoice) {
    apply({
      form: choice.form, ssqScope: same ? 'same' : 'all',
      cost: choice.preset ? plan.cost : undefined, custom: choice.preset ? undefined : 1,
      sizes: choice.preset ? undefined : choice.fixed + ':' + choice.pool + ',0:' + choice.blues,
    })
  }

  return <details className="ticket-coverage ssq-coverage" open={scope != null}>
    <summary><strong>同预算优化</strong><span>
      {current.allBankers != null && <>胆码全中 {rate(current.allBankers)} · </>}4 红及以上 {rate(current.fourRed)}
    </span><ChevronDown size={16} /></summary>
    <div className="segmented" role="group" aria-label="双色球比较范围">
      {[false, true].map(local => <button key={String(local)} className={same === local ? 'active' : ''}
        aria-pressed={same === local} onClick={() => setSame(local)}>{local ? '仅当前票型' : '全部复式和胆拖'}</button>)}
    </div>
    <p>{money(plan.cost)} 共 {candidates.length} 种规格。按整票理论概率比较，各项目标展示一种最优规格，并列时优先保留当前票面。</p>
    {[...rows].map(([choice, labels]) => <div className="coverage-result" key={[choice.form, choice.fixed, choice.pool, choice.blues].join('/')}>
      <div>
        <strong>{choice === current && '当前 · '}{shape(choice)}</strong>
        {choice !== current && <button className="text-button" onClick={() => show(choice)}
          aria-label={'预览 ' + shape(choice)}>预览此规格</button>}
      </div>
      {!!labels.length && <div className="ssq-goal">{labels.join(' · ')}</div>}
      <div>
        <span>4 红及以上 <b>{rate(choice.fourRed)}</b></span>
        {choice.allBankers != null && <span>胆码全中 <b>{rate(choice.allBankers)}</b></span>}
        <span>常规见奖 <b>{rate(choice.regularWin)}</b></span>
      </div>
    </div>)}
    <p>按 33 选 6 红、16 选 1 蓝均匀开奖计算整票概率。常规见奖指中蓝或至少一注中 4 红及以上，不含福运奖。少设胆更容易全中胆码。见奖不保证回本。</p>
  </details>
}
