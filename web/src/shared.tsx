import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { AlertCircle, CalendarClock, CheckCircle2, FolderOpen, LoaderCircle } from 'lucide-react'
import type { BudgetOption, Draw, DrawNumbers, Form, FormOption, Game, GameOverview, Play, Role, Ticket, TicketStructure } from './types'

export type TrendZone = 'main' | 'extra' | 'special' | 'p0' | 'p1' | 'p2' | 'p3' | 'p4' | 'p5'

type GameInfo = {
  label: string
  mark: string
  schedule: string
  defaultPlay: string
  positions: string[]
  zones: [TrendZone, string][]
  mainCount: number
  extraCount?: number
}

const threePositions = ['百位', '十位', '个位']
const fivePositions = ['万位', '千位', ...threePositions]
const starPositions = ['第1位', '第2位', '第3位', '第4位', '第5位', '第6位']
const positionZones = (positions: string[]) => positions.map((label, i): [TrendZone, string] => [('p' + i) as TrendZone, label])

export const games: Record<Game, GameInfo> = {
  ssq: { label: '双色球', mark: '双', schedule: '周二 / 周四 / 周日', defaultPlay: 'standard', positions: [], zones: [['main', '红球'], ['extra', '蓝球']], mainCount: 33, extraCount: 16 },
  dlt: { label: '超级大乐透', mark: '大', schedule: '周一 / 周三 / 周六', defaultPlay: 'standard', positions: [], zones: [['main', '前区'], ['extra', '后区']], mainCount: 35, extraCount: 12 },
  fc3d: { label: '福彩3D', mark: '3D', schedule: '每日开奖', defaultPlay: 'direct', positions: threePositions, zones: positionZones(threePositions), mainCount: 10 },
  kl8: { label: '快乐8', mark: '8', schedule: '每日开奖', defaultPlay: 'pick5', positions: [], zones: [['main', '全部号码']], mainCount: 80 },
  pl3: { label: '排列3', mark: 'P3', schedule: '每日开奖', defaultPlay: 'direct', positions: threePositions, zones: positionZones(threePositions), mainCount: 10 },
  pl5: { label: '排列5', mark: 'P5', schedule: '每日开奖', defaultPlay: 'standard', positions: fivePositions, zones: positionZones(fivePositions), mainCount: 10 },
  qxc: { label: '7星彩', mark: '星', schedule: '周二 / 周五 / 周日', defaultPlay: 'standard', positions: starPositions, zones: [...positionZones(starPositions), ['extra', '第7位']], mainCount: 10, extraCount: 15 },
  qlc: { label: '七乐彩', mark: '七', schedule: '周一 / 周三 / 周五', defaultPlay: 'standard', positions: [], zones: [['main', '基本号码'], ['special', '特别号码']], mainCount: 30 },
}

export const roleLabels: Record<Role, string> = { primary: '主策略', challenger: '实验策略', baseline: '随机对照' }
export const roles = ['primary', 'challenger', 'baseline'] as const

export function hasProgressiveBankers(version: string) {
  return version.startsWith('kl8-progressive-bankers-v1-') || version.startsWith('kl8-bands-distinct-v3-')
}

// Frozen tickets keep the role assigned when they were generated.
export function kl8PoolName(version: string) {
  if (version.startsWith('kl8-lottery-rotation-v1-')) return '多模型轮选'
  if (version.startsWith('kl8-lottery-weighted-v1-')) return '综合加权'
  if (version.startsWith('kl8-progressive-bankers-v1-')) return '递进选号胆拖'
  if (version.startsWith('kl8-transition-bankers-v2-')) return '转移评分胆拖'
  if (version.startsWith('kl8-lottery-bankers-v1-')) return '加权胆拖'
  if (version.startsWith('kl8-interleaved-v1-')) return '分组轮选'
  if (version.startsWith('kl8-bands-distinct-v3-') || version.startsWith('kl8-bands-distinct-v2-')) return '分区轮选去重'
  if (version.startsWith('kl8-bands-v1-')) return '分区轮选'
  if (version.startsWith('kl8-reverse-v1-')) return '反选'
}

export const pad = (value: number, game: Game) => String(value).padStart(games[game].positions.length ? 1 : 2, '0')
export const money = (value: number | null | undefined) => value == null ? '待公布' : new Intl.NumberFormat('zh-CN', {
  style: 'currency', currency: 'CNY', minimumFractionDigits: 0, maximumFractionDigits: 2,
}).format(value / 100)

export function formatDate(value: string, options: Intl.DateTimeFormatOptions) {
  return new Intl.DateTimeFormat('zh-CN', { timeZone: 'Asia/Shanghai', ...options }).format(new Date(value))
}

export const dateLabel = (value: string) => formatDate(value, { month: 'long', day: 'numeric', weekday: 'short' })
export const timeLabel = (value: string) => formatDate(value, { hour: '2-digit', minute: '2-digit', hour12: false })
export const fullTime = (value: string) => formatDate(value, { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false })

export async function api<T>(path: string, options?: RequestInit): Promise<T> {
  const url = new URL(path.replace(/^\//, ''), document.baseURI)
  const response = await fetch(url, options)
  if (!response.ok) {
    const value = await response.json().catch(() => null)
    throw new Error(value?.error || '服务暂不可用，请稍后再试。')
  }
  return response.json() as Promise<T>
}

type Remote<T> = { data: T | undefined; error: string | null; loading: boolean }
type RequestState<T> = Remote<T> & { key: string | null; path: string | null }

export function useRemote<T>(path: string | null, version = '', {
  keepFilters = false, cacheSize = 0,
}: { keepFilters?: boolean; cacheSize?: number } = {}): Remote<T> {
  const recent = useRef(new Map<string, T>())
  const key = path === null ? null : path + '|' + version
  const [state, setState] = useState<RequestState<T>>({ key: null, path: null, data: undefined, error: null, loading: false })
  useEffect(() => {
    if (!path || !key) return
    if (recent.current.has(key)) {
      setState({ key, path, data: recent.current.get(key), error: null, loading: false })
      return
    }
    const controller = new AbortController()
    api<T>(path, { signal: controller.signal }).then(data => {
      if (controller.signal.aborted) return
      if (cacheSize > 0) {
        const cache = recent.current
        const oldest = cache.keys().next().value
        if (cache.size >= cacheSize && oldest) cache.delete(oldest)
        cache.set(key, data)
      }
      setState({ key, path, data, error: null, loading: false })
    }).catch(error => {
      if (!controller.signal.aborted) setState(current => ({
        key, path, data: current.path === path ? current.data : undefined, error: error.message, loading: false,
      }))
    })
    return () => controller.abort()
  }, [key, path, cacheSize])

  if (state.key === key) return state
  const sameResource = keepFilters && path && state.path?.split('?')[0] === path.split('?')[0]
  if ((state.path === path || sameResource) && state.data !== undefined) {
    return { data: state.data, error: null, loading: true }
  }
  return { data: undefined, error: null, loading: !!path }
}

export function GameMark({ game }: { game: Game }) {
  return <span className={'game-mark ' + game} aria-hidden="true">{games[game].mark}</span>
}

export function Balls({ game, ticket, limit, winning, grouped = false, size = 'normal' }: {
  game: Game; ticket: Ticket & { special?: number | null }; limit?: number; winning?: DrawNumbers | null; grouped?: boolean; size?: 'normal' | 'small' | 'large'
}) {
  const values = ticket.main.slice(0, limit)
  const extraLabel = games[game].zones.find(([id]) => id === 'extra')?.[1] || '副区'
  const labels = [ticket.main.map(n => pad(n, game)).join(' ')]
  if (ticket.extra.length) labels.push(extraLabel + ' ' + ticket.extra.map(n => pad(n, game)).join(' '))
  if (ticket.special != null) labels.push('特别号码 ' + pad(ticket.special, game))
  return (
    <div className={'balls ' + size + ' ball-theme-' + game} role="group" aria-label={labels.join("，")}>
      {values.map((number, index) => {
        const hit = winning && (!games[game].positions.length ? winning.main.includes(number) : grouped ?
          values.slice(0, index + 1).filter(n => n === number).length <= winning.main.filter(n => n === number).length :
          winning.main[index] === number)
        const specialHit = game === 'qlc' && winning?.special === number
        return <span className={'ball main' + (hit ? ' hit' : '') + (specialHit ? ' special-hit' : '')} key={index}>{pad(number, game)}{(hit || specialHit) && <span className="sr-only"> {specialHit ? '命中特别号码' : '命中'}</span>}</span>
      })}
      {limit != null && ticket.main.length > limit && <span className="more-balls">+{ticket.main.length - limit}</span>}
      {(ticket.extra.length > 0 || ticket.special != null) && <span className="ball-separator" aria-hidden="true" />}
      {ticket.extra.map((number, index) => {
        const hit = winning?.extra.includes(number)
        return <span className={'ball extra' + (hit ? ' hit' : '')} key={index}>{pad(number, game)}{hit && <span className="sr-only"> 命中</span>}</span>
      })}
      {ticket.special != null && <span className="ball special" title="特别号码">{pad(ticket.special, game)}</span>}
    </div>
  )
}

export function Status({ type }: { type: GameOverview['phase'] | 'settled' | 'prizes' | 'preview' | 'excluded' }) {
  const labels = {
    frozen: '已留档', missed: '未留档', scheduled: '待自动留档', 'no-data': '等待同步',
    settled: '已结算', prizes: '待奖额公布', preview: '方案预览', excluded: '已排除',
  }
  const Icon = type === 'settled' || type === 'frozen' ? CheckCircle2 : type === 'missed' || type === 'excluded' ? AlertCircle : CalendarClock
  return <span className={'status ' + type}><Icon size={13} />{labels[type]}</span>
}

export function Empty({ title, children, loading, error }: { title: string; children?: ReactNode; loading?: boolean; error?: string | null }) {
  const Icon = loading ? LoaderCircle : error ? AlertCircle : FolderOpen
  return <div className="empty">
    <span className="empty-icon"><Icon size={23} className={loading ? 'spin' : ''} /></span>
    <strong>{loading ? '正在加载' : error ? '加载失败' : title}</strong>
    {error ? <p>{error}</p> : children && <p>{children}</p>}
  </div>
}

export function PanelHeading({ title, meta, action }: { title: string; meta?: ReactNode; action?: ReactNode }) {
  return <header className="panel-heading">
    <div><h2>{title}</h2>{meta && <p>{meta}</p>}</div>
    {action}
  </header>
}

export function filterSearch(search: string, updates: Record<string, string | number | undefined>) {
  const params = new URLSearchParams(search)
  for (const [name, value] of Object.entries(updates)) {
    if (value == null) params.delete(name)
    else params.set(name, String(value))
  }
  return params.size ? '?' + params : ''
}

export function GameTabs({ game, onChange }: { game: Game; onChange: (game: Game) => void }) {
  const tabs = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const container = tabs.current
    const selected = container?.querySelector<HTMLElement>('.selected')
    if (container && selected && container.scrollWidth > container.clientWidth) {
      container.scrollLeft = selected.offsetLeft - (container.clientWidth - selected.offsetWidth) / 2
    }
  }, [game])
  return <div ref={tabs} className="game-tabs" aria-label="选择彩种">
    {(Object.keys(games) as Game[]).map(item => <button type="button" key={item} className={game === item ? 'selected' : ''} onClick={() => onChange(item)} aria-pressed={item === game}>
      <GameMark game={item} /> {games[item].label}
    </button>)}
  </div>
}

export function uniqueCount(tickets: Ticket[], key: 'main' | 'extra') {
  return new Set(tickets.flatMap(ticket => ticket[key])).size
}

export function trendRange(game: Game, zone: TrendZone) {
  const count = zone === 'extra' ? games[game].extraCount || 0 : games[game].mainCount
  const offset = zone.startsWith('p') || (game === 'qxc' && zone === 'extra') ? 0 : 1
  return Array.from({ length: count }, (_, index) => index + offset)
}

export function trendNumbers(draw: Draw, zone: TrendZone) {
  if (zone === 'main' || zone === 'extra') return draw[zone]
  if (zone === 'special') return draw.special == null ? [] : [draw.special]
  return [draw.main[Number(zone[1])]]
}

export function frequencies(history: Draw[], game: Game, zone: TrendZone) {
  const results = history.map(draw => trendNumbers(draw, zone))
  return trendRange(game, zone).map(number => {
    const hits = results.map(values => values.includes(number))
    const first = hits.indexOf(true)
    return { number, hits: hits.filter(Boolean).length, gap: first < 0 ? hits.length : first }
  })
}


export const singleForm: FormOption = { id: 'single', label: '单式' }

export function formOptions(overview: GameOverview | undefined, play: string) {
  return overview?.plays.find(option => option.id === play)?.forms || [singleForm]
}

export function PlaySelect({ game, options, value, disabledPlay, onChange }: {
  game: Game; options?: Pick<Play, 'id' | 'label'>[]; value: string; disabledPlay?: string; onChange: (value: string) => void
}) {
  if (!options || options.length < 2) return null
  const label = game === 'dlt' ? '是否追加' : game === 'kl8' ? '选几' : '玩法'
  return <label><span>{label}</span><select aria-label={label} value={value} onChange={event => onChange(event.target.value)}>
    {options.map(item => <option key={item.id} value={item.id} disabled={item.id === disabledPlay}>{item.label}</option>)}
  </select></label>
}

export function FormSelect({ forms, value, onChange, recommendations = false }: {
  forms: FormOption[]; value: Form; onChange: (value: Form) => void; recommendations?: boolean
}) {
  if (forms.length < 2) return null
  return <label><span>票型</span><select aria-label="票型" value={value} onChange={event => onChange(event.target.value as Form)}>
    {forms.map(item => <option key={item.id} value={item.id} disabled={recommendations && !!item.recommendationBlock}>
      {item.label}{recommendations && item.recommendationBlock ? '（不推荐）' : ''}
    </option>)}
  </select></label>
}

export function BudgetSelect({ budgets, budget, onChange, byCount = false }: {
  budgets: BudgetOption[]; budget: BudgetOption; onChange: (cost: number) => void; byCount?: boolean
}) {
  const label = byCount ? '展开注数' : '每期成本'
  return <label className="cost-filter"><span>{label}</span><select aria-label={label} value={budget.cost} onChange={event => onChange(Number(event.target.value))}>
    {budgets.map(item => <option key={item.cost} value={item.cost}>{byCount ? item.ticketCount + ' 注 · ' + money(item.cost) : money(item.cost) + ' · ' + item.ticketCount + ' 注'}{item.expectedBestMain != null && ' · 单注最高均值 ' + item.expectedBestMain.toFixed(2)}{item.isDefault ? '（默认）' : ''}{item.presetLabel ? ' · ' + item.presetLabel : ''}{item.budgetLimits?.length ? ' · 上限 ' + item.budgetLimits.map(money).join('/') : ''}</option>)}
  </select></label>
}

export function NumberHitLegend({ special }: { special: boolean }) {
  return <p className="number-hit-legend">
    <span><i aria-hidden="true" />命中开奖号码</span>
    {special && <span><i className="special" aria-hidden="true" />命中特别号码</span>}
  </p>
}

export function StructureSummary({ structure, game, winning, action, bundle }: {
  structure: TicketStructure; game: Game; winning?: DrawNumbers; action?: ReactNode
  bundle?: { baseCount?: number; tickets: Ticket[] }
}) {
  const base = bundle?.baseCount
  const singles = base ? bundle.tickets.slice(base) : []
  return <section className="ticket-structure" aria-label="票型号码">
    <header className="structure-heading">
      <h3>{structure.label}{!!base && ' ' + base + ' 注 ＋ 单式 ' + singles.length + ' 注'}</h3>{action}
      {winning && <NumberHitLegend special={winning.special != null} />}
    </header>
    <div className="structure-zones">
      {structure.zones.map((zone, index) => {
        const position = structure.kind === 'positions' && index < games[game].positions.length
        const drawn = winning && (position ? [winning.main[index]] :
          structure.kind !== 'positions' && index === 0 ? winning.main : winning.extra)
        const numbers = [...zone.fixed, ...zone.pool]
        const markers = numbers.map((number, i) => {
          const hit = drawn && numbers.slice(0, i + 1).filter(n => n === number).length <= drawn.filter(n => n === number).length
          const special = game === 'qlc' && index === 0 && winning?.special === number
          return <b className={special ? 'special-hit' : hit ? 'hit' : undefined} key={i}>
            {pad(number, game)}{(hit || special) && <span className="sr-only"> {special ? '命中特别号码' : '命中'}</span>}
          </b>
        })
        return <div className="structure-zone" key={zone.label}>
          <strong>{zone.label}</strong>
          {!!zone.fixed.length && <div className="structure-line">
            <span>胆码 {zone.fixed.length} 个</span><div className="structure-numbers bankers">{markers.slice(0, zone.fixed.length)}</div>
          </div>}
          <div className="structure-line">
            {structure.kind !== 'positions' && <span>{zone.fixed.length ? '拖码 ' + zone.pool.length + ' 个' : '号码'}</span>}
            <div className="structure-numbers">{markers.slice(zone.fixed.length)}</div>
          </div>
          {!!zone.fixed.length && zone.take > 0 && <small>每注从拖码中取 {zone.take} 个</small>}
        </div>
      })}
    </div>
    {!!base && <details className="supplement-lines" open={singles.length <= 8}>
      <summary>另列单式 {singles.length} 注 · 与上方号码组分别计算</summary>
      {singles.map((ticket, index) => <div key={index}><span>第 {base + index + 1} 注</span>
        <Balls game={game} size="small" ticket={ticket} winning={winning}
          grouped={structure.kind === 'group3' || structure.kind === 'group6'} /></div>)}
    </details>}
  </section>
}
