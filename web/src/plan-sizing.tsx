import { useState, type FormEvent } from 'react'
import { ChevronDown, Sparkles } from 'lucide-react'
import { Empty, money, PanelHeading, useRemote } from './shared'
import type { BankerChoice, Form, Game, TicketStructure } from './types'

export function BankerOptions({ game, choices, cost, open, apply }: {
  game: Game; choices: BankerChoice[]; cost: number; open: boolean; apply: (sizes: string) => void
}) {
  const [current, ...others] = choices
  if (!current) return null
  const rate = (value: number) => (value * 100).toFixed(value < 0.01 ? 4 : 2) + '%'
  return <details className="ticket-coverage banker-options" open={open}>
    <summary><strong>胆码命中对照</strong><span>至少一胆 {rate(current.anyHit)} · 全中 {rate(current.allHit)}</span><ChevronDown size={16} /></summary>
    <p>按均匀开奖计算。{game === 'qlc' ? '七乐彩特别号计入中胆。' : game === 'dlt' ? '前后区分别核对，双区全中需要两区的胆码都开出。' : ''}
      同一区每个号码的理论命中率相同，中胆不保证中奖。</p>
    {choices.map(c => <div className="coverage-result" key={c.sizes}>
      <div><strong>{c === current && '当前 · '}{c.label}</strong>
        {c !== current && <button className="text-button" aria-label={'预览 ' + c.label} onClick={() => apply(c.sizes)}>预览此规格</button>}
      </div>
      <div><span>至少命中一胆 <b>{rate(c.anyHit)}</b></span><span>全部 {c.count} 胆命中 <b>{rate(c.allHit)}</b></span></div>
    </div>)}
    <p>{money(cost)} 同票型{others.length ? '按每种胆码数展示一种规格。切换后按自定义个数重新选号，模拟成本不变。' : '只有这一种胆码数。'}</p>
  </details>
}

type Zone = {
  label: string; range: number; totalMin: number; totalMax: number
  fixedMin: number; fixedMax: number; defaultFixed: number; defaultPool: number; width: number
}
type Sizing = { label: string; kind: TicketStructure['kind']; zones: Zone[]; unitCost: number; maxTickets: number; maxCost: number; bankerNote?: string }
type Size = { fixed: string; pool: string }

function combinations(pool: number, width: number) {
  let result = 1
  for (let i = 0; i < width; i++) result = Math.round(result * (pool - i) / (i + 1))
  return result
}

function poolRange(zone: Zone, fixed: number) {
  return [Math.max(1, zone.totalMin - fixed), Math.min(zone.totalMax, zone.range) - fixed]
}

function quote(config: Sizing, game: Game, form: Form, edits: Size[]) {
  let count = 1
  for (const [index, zone] of config.zones.entries()) {
    const { fixed: fixedText, pool: poolText } = edits[index]
    const fixed = Number(fixedText)
    const pool = Number(poolText)
    if (!/^\d+$/.test(fixedText) || fixed < zone.fixedMin || fixed > zone.fixedMax) {
      return { error: zone.label + '胆码个数应为 ' + bounds(zone.fixedMin, zone.fixedMax) + '。' }
    }
    const [min, max] = poolRange(zone, fixed)
    if (!/^\d+$/.test(poolText) || pool < min || pool > max) {
      return { error: zone.label + (fixed ? '拖码' : '号码') + '个数应为 ' + bounds(min, max) + '。' }
    }
    if (config.kind === 'positions') {
      count *= pool
    } else {
      count *= combinations(pool, zone.width - fixed) * (config.kind === 'group3' ? 2 : 1)
    }
  }

  if (config.kind === 'positions') {
    const front = game === 'qxc' && form !== 'multiple_back'
    if (!(front ? edits.slice(0, 6) : edits).some(entry => Number(entry.pool) > 1)) {
      return { error: (front ? '前六位' : '定位复式') + '至少有一个位置要选 2 个或更多号码。' }
    }
  }
  if (count > config.maxTickets) {
    return { error: '会展开 ' + count.toLocaleString('zh-CN') + ' 注，预计 ' + money(count * config.unitCost) + '，超出单票 ' + money(config.maxCost) + ' 上限。请减少号码个数。' }
  }
  return { count }
}

const bounds = (min: number, max: number) => (min === max ? String(min) : min + '–' + max) + ' 个'

export function PlanSizing({ game, play, form, generating, sizes, clear, apply }: {
  game: Game; play: string; form: Form; generating: boolean; sizes?: string; clear: () => void; apply: (sizes: string) => void
}) {
  const options = useRemote<Sizing>('/api/preview/sizing?' + new URLSearchParams({ game, play, form }))
  const [draft, setDraft] = useState<Size[]>()
  const restored = sizes?.split(',').map(pair => {
    const [fixed, pool] = pair.split(':')
    return { fixed, pool }
  })
  const saved = restored && restored.length === options.data?.zones.length &&
    restored.every(size => size.fixed && size.pool) ? restored : undefined
  return <section className="panel plan-sizing" aria-label="自定义号码个数">
    <PanelHeading title="自定义号码个数" meta={options.data && options.data.label + ' · 单票上限 ' + money(options.data.maxCost)} />
    {options.data?.bankerNote && <p className="hint">{options.data.bankerNote}</p>}
    {options.data ? <SizeEditor config={options.data} game={game} form={form} generating={generating} draft={saved ?? draft}
      update={value => { setDraft(value); clear() }} apply={apply} /> :
      <Empty title="暂无可选数量" loading={options.loading} error={options.error} />}
  </section>
}

function SizeEditor({ config, game, form, generating, draft, update, apply }: {
  config: Sizing; game: Game; form: Form; generating: boolean; draft?: Size[]; update: (sizes: Size[]) => void; apply: (sizes: string) => void
}) {
  const edits = draft ?? config.zones.map(zone => ({ fixed: String(zone.defaultFixed), pool: String(zone.defaultPool) }))
  const { count, error } = quote(config, game, form, edits)

  function change(index: number, part: keyof Size, value: string) {
    update(edits.map((size, i) => i === index ? { ...size, [part]: value } : size))
  }

  function submit(event: FormEvent) {
    event.preventDefault()
    if (count == null || generating) return
    apply(edits.map(({ fixed, pool }) => Number(fixed) + ':' + Number(pool)).join(','))
  }

  return <form className="plan-sizing-body" noValidate onSubmit={submit}>
    <div className={'plan-size-zones' + (config.kind === 'positions' ? ' positions' : '')}>
      {config.zones.map((zone, index) => {
        const size = edits[index]
        const fixed = Math.min(Math.max(Number(size.fixed), zone.fixedMin), zone.fixedMax)
        const [poolMin, poolMax] = poolRange(zone, fixed)
        return <fieldset className="plan-size-zone" key={zone.label}>
          <legend>{zone.label}</legend>
          <div className="plan-size-fields">
            {zone.fixedMax > 0 && <SizeField label="胆码" name={zone.label + '胆码个数'} value={size.fixed}
              min={zone.fixedMin} max={zone.fixedMax} change={value => change(index, 'fixed', value)} />}
            <SizeField label={zone.fixedMax ? '拖码' : undefined}
              name={zone.label + (zone.fixedMax ? '拖码个数' : '个数')} value={size.pool} min={poolMin} max={poolMax}
              change={value => change(index, 'pool', value)} />
          </div>
        </fieldset>
      })}
    </div>
    <div className="plan-sizing-submit">
      <output aria-live="polite" aria-atomic="true">
        {error ? <span className="plan-size-error">{error}</span> : <>
          <strong>{count?.toLocaleString('zh-CN')} 注</strong>
          <span>预计 {money((count ?? 0) * config.unitCost)}</span>
        </>}
      </output>
      <button type="submit" className="ledger-primary" disabled={count == null || generating}>
        <Sparkles size={16} />{generating ? '生成中' : '生成推荐'}
      </button>
    </div>
  </form>
}

function SizeField({ label, name, value, min, max, change }: {
  label?: string; name: string; value: string; min: number; max: number; change: (value: string) => void
}) {
  return <label className="plan-size-field">
    {label && <span>{label}</span>}
    <input type="number" inputMode="numeric" min={min} max={max} step={1} value={value}
      aria-label={name} readOnly={min === max && value === String(min)} onChange={event => change(event.target.value)} />
    <small>{bounds(min, max)}</small>
  </label>
}
