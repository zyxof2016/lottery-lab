import { useEffect, useState } from 'react'
import {
  Archive, Calculator, CalendarDays, ChevronRight, FlaskConical, LayoutDashboard, LineChart,
  ListChecks, Menu, RefreshCw, Sparkles, WalletCards, Wifi, X,
} from 'lucide-react'
import { api, GameMark, games, timeLabel } from './shared'
import { Dashboard, DrawsPage, PlanPage } from './pages'
import { CalculatorPage } from './calculator'
import { TrendsPage } from './trends'
import { PlanPurchaseDialog, type PlanPurchase } from './ledger-entry'
import { useLedger } from './ledger-store'
import { LedgerPage } from './ledger'
import { ArchivesPage, ReviewPage } from './review'
import type { Game, Overview, Page } from './types'

const navigation = [
  { id: 'home', label: '工作台', icon: LayoutDashboard },
  { id: 'plan', label: '推荐方案', icon: Sparkles },
  { id: 'draws', label: '开奖历史', icon: CalendarDays },
  { id: 'calculator', label: '算奖工具', icon: Calculator },
  { id: 'ledger', label: '购彩账本', icon: WalletCards },
  { id: 'trends', label: '号码走势', icon: LineChart },
  { id: 'archives', label: '留档记录', icon: Archive },
  { id: 'review', label: '策略复盘', icon: ListChecks },
] as const

function readRoute() {
  const [path, search = ''] = location.hash.replace(/^#\/?/, '').split('?')
  const [page, game, issue] = path.split('/')
  return {
    page: navigation.some(item => item.id === page) ? page as Page : 'home' as Page,
    game: Object.hasOwn(games, game) ? game as Game : 'ssq' as Game,
    issue: /^\d{5,7}$/.test(issue || '') ? issue : undefined,
    archiveSearch: page === 'archives' && search ? '?' + search : '',
    reviewSearch: page === 'review' ? search : '',
  }
}

export function App() {
  const [route, setRoute] = useState(readRoute)
  const [overview, setOverview] = useState<Overview>()
  const [initialError, setInitialError] = useState<string | null>(null)
  const [mobileOpen, setMobileOpen] = useState(false)
  const [syncing, setSyncing] = useState(false)
  const [toast, setToast] = useState('')
  const [refreshKey, setRefreshKey] = useState(0)
  const [purchase, setPurchase] = useState<PlanPurchase>()
  const ledger = useLedger()
  const { game, page, issue, archiveSearch, reviewSearch } = route

  useEffect(() => {
    const onHash = () => {
      const next = readRoute()
      setRoute(current => {
        if (current.page !== next.page || current.game !== next.game) window.scrollTo({ top: 0 })
        return next
      })
      setMobileOpen(false)
    }
    addEventListener('hashchange', onHash)
    return () => removeEventListener('hashchange', onHash)
  }, [])

  useEffect(() => {
    let active = true
    const load = () => api<Overview>('/api/overview').then(result => {
      if (active) {
        setOverview(result)
        setInitialError(null)
      }
    }).catch(error => {
      if (active) setInitialError(error.message)
    })
    load()
    const timer = window.setInterval(load, 15_000)
    return () => { active = false; clearInterval(timer) }
  }, [])

  useEffect(() => {
    if (!toast) return
    const timer = window.setTimeout(() => setToast(''), 5200)
    return () => clearTimeout(timer)
  }, [toast])

  const selected = overview?.games.find(item => item.game === game)
  const now = overview?.now || new Date().toISOString()
  const version = [selected?.drawRevisionCount, selected?.next?.drawAt, selected?.archiveCount, refreshKey].join('|')
  const lastSync = overview?.games.map(item => item.sync.succeededAt).filter(Boolean).sort().at(-1)
  const title = navigation.find(item => item.id === page)!.label

  function navigate(next: Page, nextGame: Game = game, target?: string) {
    location.hash = '/' + next + '/' + nextGame + (target ? '/' + target : '')
    setMobileOpen(false)
  }

  async function sync() {
    if (syncing) return
    setSyncing(true)
    try {
      const result = await api<{ refreshed: boolean; overview: Overview }>('/api/sync', { method: 'POST' })
      setOverview(result.overview)
      setInitialError(null)
      const unavailable = result.overview.games.filter(item => item.sync.error)
      setToast(!result.refreshed ? '开奖正在同步或刚刚更新，请稍后查看。' :
        unavailable.length ? unavailable.map(item => item.name).join('、') + '暂未更新，已保留现有数据。' : '已同步官方开奖。')
      setRefreshKey(key => key + 1)
    } catch (error) {
      setToast(error instanceof Error ? error.message : '同步失败，请重试。')
    } finally {
      setSyncing(false)
    }
  }

  return <div className="shell">
    {mobileOpen && <button type="button" className="nav-scrim" aria-label="关闭导航" onClick={() => setMobileOpen(false)} />}
    <aside className={'sidebar' + (mobileOpen ? ' open' : '')}>
      <a className="brand" href={'#/home/' + game} aria-label="彩票实验室首页">
        <span className="brand-icon"><FlaskConical size={23} strokeWidth={2.15} /></span>
        <span><strong>彩票实验室</strong><small>LOTTERY LAB</small></span>
      </a>
      <button type="button" className="icon-button sidebar-close" aria-label="关闭导航" onClick={() => setMobileOpen(false)}><X size={21} /></button>
      <nav className="main-nav" aria-label="主导航">
        <span className="nav-label">工作空间</span>
        {navigation.map(({ id, label, icon: Icon }) => <a href={'#/' + id + '/' + game} key={id} className={page === id ? 'active' : ''} aria-current={page === id ? 'page' : undefined}>
          <Icon size={18} strokeWidth={1.95} /><span>{label}</span>{page === id && <span className="nav-active-mark" />}
        </a>)}
      </nav>
      <div className="sidebar-games">
        <span className="nav-label">彩种</span>
        {(Object.keys(games) as Game[]).map(item => <button className={game === item ? 'active' : ''} type="button" onClick={() => navigate(page, item)} key={item} aria-pressed={game === item}>
          <GameMark game={item} /><span>{games[item].label}</span>
          {game === item && <CheckMark />}
        </button>)}
      </div>
      <div className="sidebar-footer">
        <span className="server-icon"><Wifi size={16} /></span>
        <div><strong>官方开奖数据</strong><span>{lastSync ? '最近同步 ' + timeLabel(lastSync) : '等待首次同步'}</span></div>
      </div>
    </aside>
    <div className="workspace">
      <header className="topbar">
        <div className="breadcrumb">
          <button type="button" className="icon-button menu-toggle" aria-label="打开导航" aria-expanded={mobileOpen} onClick={() => setMobileOpen(true)}><Menu size={22} /></button>
          <span>彩票实验室</span><ChevronRight size={14} /><strong>{title}</strong>
        </div>
        <div className="top-actions">
          <span className="data-feed"><i />{lastSync ? '官方数据' : '等待同步'}</span>
          <button type="button" className="secondary sync-button" onClick={sync} disabled={syncing}>
            <RefreshCw size={15} className={syncing ? 'spin' : ''} />{syncing ? '同步中' : '同步开奖'}
          </button>
        </div>
      </header>
      <main className="main-content" id="main">
        {initialError && !overview && <div className="inline-alert" role="alert">{initialError}</div>}
        {page === 'home' && <Dashboard game={game} selected={selected} overview={overview} now={now} version={version} navigate={navigate} />}
        {page === 'plan' && <PlanPage key={game} game={game} overview={selected} version={version} navigate={navigate} notice={setToast} onPurchase={setPurchase} />}
        {page === 'draws' && <DrawsPage key={game} game={game} overview={selected} version={version} navigate={navigate} />}
        {page === 'calculator' && <CalculatorPage key={game + '/' + (issue || '')} game={game} issue={issue} overview={selected} version={version} navigate={navigate} />}
        {page === 'ledger' && <LedgerPage ledger={ledger} game={game} overview={overview?.games} refreshKey={refreshKey} notice={setToast} />}
        {page === 'trends' && <TrendsPage key={game} game={game} version={version} navigate={navigate} />}
        {page === 'archives' && <ArchivesPage key={game + archiveSearch} game={game} issue={issue} search={archiveSearch} overview={selected} version={version} navigate={navigate} notice={setToast} onPurchase={setPurchase} />}
        {page === 'review' && <ReviewPage key={game + reviewSearch} game={game} overview={selected} version={version} navigate={navigate} search={reviewSearch} />}
        <footer className="footnote">彩票实验室 <span /> 方案为模拟记录，走势图用于回顾历史开奖。</footer>
      </main>
    </div>
    {purchase && <PlanPurchaseDialog selection={purchase} ledger={ledger} close={() => setPurchase(undefined)} onSaved={row => {
      setPurchase(undefined)
      navigate('ledger', row.game)
      setToast('推荐票已记到账本。')
    }} />}
    {!!toast && <div className="toast" role="status">{toast}<button type="button" className="icon-button" aria-label="关闭提示" onClick={() => setToast('')}><X size={15} /></button></div>}
  </div>
}

function CheckMark() {
  return <span className="current-game-dot" aria-hidden="true" />
}
