import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { History, Layers3, LineChart, MoveHorizontal, ScanLine } from 'lucide-react'
import { PageIntro, type Navigate } from './pages'
import { Empty, frequencies, games, pad, PanelHeading, trendNumbers, trendRange, useRemote, type TrendZone } from './shared'
import type { Draw, Game } from './types'

const views = [['chart', '逐期走势'], ['hits', '出现次数'], ['gap', '当前遗漏']] as const
type View = typeof views[number][0]
type ChartOptions = { showGaps: boolean; showLine: boolean; highlight: string }

export function TrendsPage({ game, version, navigate }: { game: Game; version: string; navigate: Navigate }) {
  const [sample, setSample] = useState(30)
  const [zone, setZone] = useState<TrendZone>(games[game].zones[0][0])
  const [view, setView] = useState<View>('chart')
  const [display, setDisplay] = useState<ChartOptions>({ showGaps: false, showLine: true, highlight: '' })
  const rows = useRemote<Draw[]>('/api/draws?game=' + game + '&limit=' + sample, version)
  const draws = rows.data
  const zones = games[game].zones
  const zoneLabel = zones.find(([id]) => id === zone)?.[1] ?? ''
  const title = view === 'chart' ? zoneLabel + '逐期走势图' : view === 'hits' ? '号码出现次数' : '号码当前遗漏'
  return <>
    <PageIntro title="号码走势" description="按期查看开出号码，也可比较出现次数和遗漏。" game={game} navigate={navigate} page="trends" />
    <div className="panel control-strip">
      <label><span>样本区间</span><select aria-label="样本区间" value={sample} onChange={event => setSample(Number(event.target.value))}>
        {[15, 30, 60, 120].map(n => <option key={n} value={n}>近 {n} 期</option>)}
      </select></label>
      {zones.length > 1 && <label><span>号码范围</span><select aria-label="号码范围" value={zone} onChange={event => {
        setZone(event.target.value as TrendZone)
        setDisplay(current => ({ ...current, highlight: '' }))
      }}>
        {zones.map(([id, name]) => <option value={id} key={id}>{name}</option>)}
      </select></label>}
      <div><span>视图</span><div className="segmented" aria-label="走势视图">
        {views.map(([id, label]) => <button type="button" key={id} aria-pressed={view === id} className={view === id ? 'active' : ''}
          onClick={() => setView(id)}>{label}</button>)}
      </div></div>
    </div>
    <section className="panel trend-full">
      <PanelHeading title={title} meta={draws?.length ? '实际样本 ' + draws.length + ' 期 · 截至第 ' + draws[0].issue + ' 期' : undefined}
        action={<span className="feature-icon">{view === 'chart' ? <LineChart size={18} /> : <Layers3 size={18} />}</span>} />
      {!!draws?.length && rows.error && <div className="hint" role="status">暂未更新，仍显示上次读取的开奖。</div>}
      {draws?.length ? view === 'chart'
        ? <TrendMatrix key={zone} draws={draws} game={game} zone={zone} title={title}
          display={display} change={patch => setDisplay(current => ({ ...current, ...patch }))} />
        : <TrendStats draws={draws} game={game} zone={zone} metric={view} />
        : <Empty title="暂无号码走势" loading={rows.loading} error={rows.error} />}
    </section>
    <div className="page-links"><button type="button" className="text-button" onClick={() => navigate('draws', game)}><History size={16} />核对历史开奖</button></div>
  </>
}

function TrendStats({ draws, game, zone, metric }: { draws: Draw[]; game: Game; zone: TrendZone; metric: 'hits' | 'gap' }) {
  const data = useMemo(() => frequencies(draws, game, zone), [draws, game, zone])
  const max = Math.max(1, ...data.map(row => row[metric]))
  return <>
    <div className="frequency-grid">{data.map(row => <div className="frequency-cell" key={row.number} title={row.hits === 0 ? '样本期间未出现' : undefined}>
      <span>{pad(row.number, game)}</span><strong>{metric === 'gap' && row.hits === 0 ? '≥' : ''}{row[metric]}</strong>
      <i aria-hidden="true"><b style={{ width: (row[metric] / max * 100) + '%' }} /></i>
    </div>)}</div>
    {metric === 'gap' && <div className="hint"><ScanLine size={16} />遗漏从最新往期开奖计数。样本内从未出现的号码标记为「≥样本期数」。</div>}
  </>
}

function buildRows(draws: Draw[], numbers: number[], zone: TrendZone) {
  const gaps = numbers.map(() => 0)
  const seen = new Set<number>()
  return [...draws].reverse().map(draw => {
    const values = trendNumbers(draw, zone)
    const opened = new Set(values)
    const cells = numbers.map((number, index) => {
      const hit = opened.has(number)
      if (hit) seen.add(number)
      gaps[index] = hit ? 0 : gaps[index] + 1
      return { hit, gap: gaps[index], lowerBound: !seen.has(number) }
    })
    return { draw, cells, values }
  }).reverse()
}

function TrendMatrix({ draws, game, zone, title, display, change }: {
  draws: Draw[]; game: Game; zone: TrendZone; title: string; display: ChartOptions; change: (patch: Partial<ChartOptions>) => void
}) {
  const { showGaps, showLine, highlight } = display
  const [wide, setWide] = useState(false)
  const scroller = useRef<HTMLDivElement>(null)
  const table = useRef<HTMLTableElement>(null)
  const pinned = useRef<HTMLDivElement>(null)
  const canvas = useRef<HTMLCanvasElement>(null)
  const numbers = useMemo(() => trendRange(game, zone), [game, zone])
  const rows = useMemo(() => buildRows(draws, numbers, zone), [draws, numbers, zone])
  const canConnect = rows.length > 1 && rows.every(row => row.values.length === 1)

  useLayoutEffect(() => {
    const container = scroller.current
    if (!container) return
    const measure = () => setWide(container.scrollWidth > container.clientWidth)
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(container)
    return () => observer.disconnect()
  }, [numbers.length])

  useLayoutEffect(() => {
    const surface = canvas.current
    const grid = table.current
    if (!surface || !grid) return

    function paint(surface: HTMLCanvasElement, grid: HTMLTableElement) {
      const ctx = surface.getContext('2d')
      if (!ctx) return
      const rect = grid.getBoundingClientRect()
      const scale = Math.min(devicePixelRatio || 1, 2, 4096 / Math.max(rect.width, rect.height))
      surface.width = Math.ceil(rect.width * scale)
      surface.height = Math.ceil(rect.height * scale)
      ctx.scale(scale, scale)
      ctx.strokeStyle = getComputedStyle(grid).getPropertyValue('--trend-ink').trim()
      ctx.globalAlpha = 0.34
      ctx.lineWidth = 1.6
      ctx.beginPath()
      grid.querySelectorAll('.trend-hit').forEach((marker, i) => {
        const dot = marker.getBoundingClientRect()
        const x = dot.left - rect.left + dot.width / 2
        const y = dot.top - rect.top + dot.height / 2
        if (i === 0) ctx.moveTo(x, y)
        else ctx.lineTo(x, y)
      })
      ctx.stroke()
    }

    paint(surface, grid)
    const observer = new ResizeObserver(() => paint(surface, grid))
    observer.observe(grid)
    return () => observer.disconnect()
  }, [rows, canConnect, showLine])

  useLayoutEffect(() => {
    const container = scroller.current
    const header = table.current?.querySelector<HTMLElement>('[data-number="' + highlight + '"]')
    if (container && header) {
      const rect = container.getBoundingClientRect()
      const cell = header.getBoundingClientRect()
      const pinnedWidth = table.current?.tHead?.rows[0].cells[0].offsetWidth ?? 0
      if (cell.left < rect.left + pinnedWidth || cell.right > rect.right) {
        container.scrollLeft += cell.left - rect.left - rect.width / 2 + cell.width / 2
      }
    }
  }, [highlight])

  const tone = zone === 'extra' ? 'blue' : zone === 'special' ? 'gold' : game === 'ssq' ? 'red' : 'purple'

  const compact = numbers.length <= 10
  const minWidth = numbers.length * (compact ? 24 : 31) + 88
  const headings = <>
    <colgroup><col className="trend-period-column" />{numbers.map(number => <col key={number} />)}</colgroup>
    <thead><tr>
      <th scope="col">期号</th>
      {numbers.map(number => <th scope="col" key={number} data-number={number}
        className={highlight === String(number) ? 'trend-focus' : undefined}>{pad(number, game)}</th>)}
    </tr></thead>
  </>
  return <div className={'trend-matrix' + (compact ? ' compact' : '')} data-tone={tone}>
    <div className="trend-matrix-tools">
      <label className="trend-number-picker"><span>高亮号码</span><select aria-label="高亮号码" value={highlight} onChange={event => change({ highlight: event.target.value })}>
        <option value="">全部</option>
        {numbers.map(number => <option key={number} value={number}>{pad(number, game)}</option>)}
      </select></label>
      <label className="trend-checkbox"><input type="checkbox" checked={showGaps} onChange={event => change({ showGaps: event.target.checked })} />显示遗漏</label>
      {canConnect && <label className="trend-checkbox"><input type="checkbox" checked={showLine} onChange={event => change({ showLine: event.target.checked })} />显示连线</label>}
    </div>
    <div className="trend-legend" id="trend-legend">
      <span><i aria-hidden="true" />开出</span><span>最新一期在上</span>
      {wide && <span><MoveHorizontal size={15} aria-hidden="true" />左右滑动查看全部号码</span>}
    </div>
    <div className="trend-scroll-area">
      <div className="trend-pinned" aria-hidden="true" ref={pinned}>
        <table className="trend-table" style={{ minWidth }}>{headings}</table>
      </div>
      <div className="trend-board" ref={scroller} tabIndex={0} role="region" aria-label={title} aria-describedby="trend-legend"
        onScroll={event => { if (pinned.current) pinned.current.scrollLeft = event.currentTarget.scrollLeft }}>
        <div className="trend-board-content" style={{ minWidth }}>
          <table className="trend-table" ref={table} aria-label={title}>
            {headings}
            <tbody>{rows.map(({ draw, cells, values }, rowIndex) => <tr key={draw.issue} className={rowIndex === 0 ? 'trend-latest' : undefined}>
              <th scope="row">
                <strong>{draw.issue}</strong><time dateTime={draw.date}>{draw.date.slice(5)}</time>
                <span className="sr-only">开奖号码 {values.map(number => pad(number, game)).join('、')}</span>
              </th>
              {cells.map(({ hit, gap, lowerBound }, index) => <td key={numbers[index]}
                className={highlight === String(numbers[index]) ? 'trend-focus' : undefined}>
                {hit ? <span className="trend-hit">{pad(numbers[index], game)}<span className="sr-only"> 开出</span></span> :
                  showGaps && <span className="trend-gap">{lowerBound ? '≥' : ''}{gap}</span>}
              </td>)}
            </tr>)}</tbody>
          </table>
          {canConnect && showLine && <canvas ref={canvas} className="trend-line" aria-hidden="true" />}
        </div>
      </div>
    </div>
    {showGaps && <p className="trend-omission-note">遗漏按历史期次累加，开出时归零。此前在样本中未开出，显示至少遗漏多少期。</p>}
  </div>
}
