import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { X } from 'lucide-react'
import { EntryError, EntryFields, multiplierId, NumberField, readEntry, readMultiplier, type Entries, type EntryIssue, type EntrySchema } from './calculator-entry'
import { Balls, FormSelect, formOptions, games, money, PlaySelect, StructureSummary, useRemote } from './shared'
import { readAmount, type Ledger, type PurchaseRecord } from './ledger-store'
import type { Draw, Form, Game, GameOverview, Issue, Plan } from './types'

export type PlanPurchase = { plan: Plan; issue: Issue; playLabel?: string }

export function BookDialog({ title, close, busy, children }: {
  title: string; close: () => void; busy?: boolean; children: ReactNode
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => { dialog.current?.showModal() }, [])
  return <dialog ref={dialog} className="ledger-dialog" aria-labelledby="ledger-dialog-title" onCancel={event => {
    event.preventDefault()
    if (!busy) close()
  }}>
    <div className="ledger-dialog-heading">
      <h2 id="ledger-dialog-title">{title}</h2>
      <button type="button" className="icon-button" aria-label="关闭" onClick={close} disabled={busy}><X size={21} /></button>
    </div>
    {children}
  </dialog>
}

function AmountField({ label, value, change, placeholder }: {
  label: string; value: string; change: (value: string) => void; placeholder?: string
}) {
  return <label className="ledger-label"><span>{label}</span>
    <input type="text" value={value} inputMode="decimal" maxLength={12} placeholder={placeholder}
      onChange={event => change(event.target.value)} />
  </label>
}

function SaveFooter({ busy, disabled, close, label = '保存到购彩账本' }: { busy?: boolean; disabled?: boolean; close: () => void; label?: string }) {
  return <div className="ledger-dialog-actions">
    <button type="button" className="secondary" onClick={close} disabled={busy}>取消</button>
    <button type="submit" className="ledger-primary" disabled={busy || disabled}>{busy ? '保存中' : label}</button>
  </div>
}

export function PlanPurchaseDialog({ selection, ledger, close, onSaved }: {
  selection: PlanPurchase; ledger: Ledger; close: () => void; onSaved: (row: PurchaseRecord) => void
}) {
  const { plan, issue, playLabel } = selection
  const game = issue.game
  const single = (plan.form || 'single') === 'single'
  const [selected, setSelected] = useState(() => single ? plan.tickets.map((_, index) => index) : [])
  const [times, setTimes] = useState('1')
  const [paid, setPaid] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const tickets = single ? plan.tickets.filter((_, index) => selected.includes(index)) : plan.tickets
  const unitCost = plan.cost / plan.tickets.length
  const estimated = tickets.length * unitCost * Number(times)

  function toggle(index: number) {
    setError('')
    setSelected(current => current.includes(index) ? current.filter(item => item !== index) : [...current, index])
  }

  async function save(event: FormEvent) {
    event.preventDefault()
    if (busy) return
    setError('')
    setBusy(true)
    try {
      if (!tickets.length) throw new Error('请勾选实际买到的单式号码。')
      const multiplier = readMultiplier(times)
      const row = await ledger.add({
        game, issue: issue.issue, play: plan.play, form: plan.form || 'single', multiplier,
        numbers: { kind: 'recommendation', tickets, structure: plan.structure, baseCount: plan.baseCount, name: plan.name, version: plan.version },
      }, readAmount(paid, null))
      onSaved(row)
    } catch (error) {
      setError(error instanceof Error ? error.message : '账本保存失败。')
    } finally {
      setBusy(false)
    }
  }

  return <BookDialog title="记为已购" close={close} busy={busy}>
    <form className="ledger-dialog-body" noValidate onSubmit={save}>
      <p className="ledger-context">{[games[game].label + ' · 第 ' + issue.issue + ' 期', playLabel, plan.structure?.label || '单式'].filter(Boolean).join(' · ')}</p>
      {single ? <>
        <div className="ledger-pick-heading"><strong>勾选实际已购号码</strong>
          <button type="button" className="text-button" onClick={() => {
            setError('')
            setSelected(selected.length === plan.tickets.length ? [] : plan.tickets.map((_, i) => i))
          }}>{selected.length === plan.tickets.length ? '取消全选' : '全选'}</button>
        </div>
        <div className="ledger-picks">{plan.tickets.map((ticket, index) => <label key={index}>
          <input type="checkbox" aria-label={'已购第 ' + (index + 1) + ' 注'} checked={selected.includes(index)} onChange={() => toggle(index)} />
          <span>第 {index + 1} 注</span><Balls game={game} ticket={ticket} size="small" />
        </label>)}</div>
      </> : <>
        <p className="ledger-context">{plan.baseCount ? "原号码组和另列单式一起入账" : "按整张票型入账"}，共 {tickets.length} 个展开组合。</p>
        {plan.structure && <StructureSummary game={game} bundle={plan} structure={plan.structure} />}
      </>}
      <div className="ledger-amounts">
        <NumberField id={multiplierId} label="票面倍数" value={times} change={(_, value) => setTimes(value)} numeric maxLength={2} />
        <AmountField label="实付金额（元）" value={paid} change={setPaid} placeholder={Number.isFinite(estimated) && estimated > 0 ? String(estimated / 100) : '按票面计算'} />
      </div>
      <p className="ledger-context">已选 {tickets.length} 组 · {Number.isFinite(estimated) ? money(estimated) : money(0)}。实付金额留空时按票面计算。</p>
      {error && <div className="inline-alert" role="alert">{error}</div>}
      <SaveFooter busy={busy} disabled={!tickets.length} close={close} />
    </form>
  </BookDialog>
}

export function ManualPurchaseDialog({ game: initialGame, overview, ledger, close, onSaved }: {
  game: Game; overview?: GameOverview[]; ledger: Ledger; close: () => void; onSaved: (row: PurchaseRecord) => void
}) {
  const [game, setGame] = useState(initialGame)
  const [play, setPlay] = useState(games[game].defaultPlay)
  const [form, setForm] = useState<Form>('single')
  const [period, setPeriod] = useState<string>()
  const [times, setTimes] = useState('1')
  const [paid, setPaid] = useState('')
  const [entries, setEntries] = useState<Entries>({})
  const [entryError, setEntryError] = useState<EntryIssue>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const info = overview?.find(row => row.game === game)
  const history = useRemote<Draw[]>('/api/draws?game=' + game + '&limit=15')
  const likelyIssue = info?.next?.issue || info?.latest?.issue || history.data?.[0]?.issue || ''
  const issue = period ?? likelyIssue
  const setup = useRemote<{ schema: EntrySchema }>('/api/calculator?' + new URLSearchParams({ game, play, form }))
  const schema = setup.data?.schema
  const current = history.data?.filter(row => row.issue !== info?.next?.issue)

  function update(id: string, value: string) {
    setEntryError(undefined)
    setError('')
    if (period === undefined && issue) setPeriod(issue)
    if (id === multiplierId) setTimes(value)
    else setEntries(existing => ({ ...existing, [id]: value }))
  }

  async function save(event: FormEvent) {
    event.preventDefault()
    if (!schema || busy) return
    setEntryError(undefined)
    setError('')
    setBusy(true)
    try {
      const groups = readEntry(schema, game, form, entries)
      const row = await ledger.add({
        game, issue: issue.normalize('NFKC').trim(), play, form, multiplier: readMultiplier(times),
        numbers: { kind: 'manual', groups, labels: schema.fields.map(field => field.label) },
      }, readAmount(paid, null))
      onSaved(row)
    } catch (error) {
      if (error instanceof EntryError) {
        setEntryError(error)
        document.getElementById(error.id)?.focus()
      } else setError(error instanceof Error ? error.message : '账本保存失败。')
    } finally {
      setBusy(false)
    }
  }

  return <BookDialog title="记录自选票" busy={busy} close={close}>
    <form className="ledger-dialog-body" noValidate onSubmit={save}>
      <div className="ledger-dialog-controls">
        <label><span>彩种</span><select aria-label="彩种" value={game} onChange={event => {
          const next = event.target.value as Game
          setGame(next)
          setPlay(games[next].defaultPlay)
          setForm('single')
          setPeriod(undefined)
          setEntries({})
          setEntryError(undefined)
          setError('')
        }}>{(Object.keys(games) as Game[]).map(id => <option key={id} value={id}>{games[id].label}</option>)}</select></label>
        <label className="ledger-label"><span>票面期号</span>
          <input type="text" aria-label="票面期号" list="ledger-periods" value={issue} onChange={event => setPeriod(event.target.value)} inputMode="numeric" maxLength={7} placeholder="按票面填写" />
          <datalist id="ledger-periods">
            {info?.next && <option value={info.next.issue}>待开奖 · {info.next.date}</option>}
            {current?.map(row => <option key={row.issue} value={row.issue}>已开奖 · {row.date}</option>)}
          </datalist>
        </label>
        <PlaySelect game={game} options={info?.plays} value={play} onChange={value => {
          setPlay(value)
          if (!formOptions(info, value).some(option => option.id === form)) setForm('single')
          setEntryError(undefined)
          setError('')
        }} />
        <FormSelect forms={formOptions(info, play)} value={form} onChange={value => {
          setForm(value)
          setEntryError(undefined)
          setError('')
        }} />
      </div>
      {schema && <EntryFields schema={schema} game={game} form={form} entries={entries} error={entryError} change={update} />}
      <div className="ledger-amounts">
        <NumberField id={multiplierId} label="票面倍数" value={times} change={update} error={entryError} numeric maxLength={2} />
        <AmountField label="实付金额（元）" value={paid} change={setPaid} placeholder="留空按票面计算" />
      </div>
      {setup.error && <div className="inline-alert" role="alert">{setup.error}</div>}
      {error && <div className="inline-alert" role="alert">{error}</div>}
      <SaveFooter busy={busy} disabled={!schema} close={close} />
    </form>
  </BookDialog>
}

export function EditPurchaseDialog({ row, ledger, close }: { row: PurchaseRecord; ledger: Ledger; close: () => void }) {
  const [paid, setPaid] = useState(String(row.paid / 100))
  const [received, setReceived] = useState(row.received === null ? '' : String(row.received / 100))
  const [error, setError] = useState('')
  function save(event: FormEvent) {
    event.preventDefault()
    try {
      ledger.edit(row.id, readAmount(paid, row.paid) ?? row.paid, readAmount(received, null))
      close()
    } catch (error) {
      setError(error instanceof Error ? error.message : '账本保存失败。')
    }
  }
  return <BookDialog title="修改实际流水" close={close}>
    <form className="ledger-dialog-body" noValidate onSubmit={save}>
      <p className="ledger-context">{games[row.game].label} · 第 {row.issue} 期</p>
      <div className="ledger-amounts">
        <AmountField label="实付金额（元）" value={paid} change={setPaid} />
        <AmountField label="实际到账（元）" value={received} change={setReceived} placeholder="未兑奖请留空" />
      </div>
      {error && <div className="inline-alert" role="alert">{error}</div>}
      <SaveFooter close={close} label="保存流水" />
    </form>
  </BookDialog>
}
