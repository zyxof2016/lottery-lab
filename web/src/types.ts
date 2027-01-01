export type Game = 'ssq' | 'dlt' | 'fc3d' | 'kl8' | 'pl3' | 'pl5' | 'qxc' | 'qlc'
export type Role = 'primary' | 'challenger' | 'baseline'
export type Page = 'home' | 'plan' | 'draws' | 'calculator' | 'ledger' | 'trends' | 'archives' | 'review'

export type Form = 'single' | 'multiple' | 'multiple_front' | 'multiple_back' | 'multiple_both' | 'dantuo' | 'dantuo_front' | 'dantuo_back' | 'dantuo_both'
export type BudgetOption = { poolSize?: number; expectedBestMain?: number; cost: number; ticketCount: number; isDefault: boolean; budgetLimits?: number[]; presetLabel?: string }
export type FormOption = { id: Form; label: string; recommendationBlock?: string }
export type Play = { id: string; label: string; forms: FormOption[] }
export type TicketStructure = {
  label: string
  kind: 'sets' | 'positions' | 'group3' | 'group6' | 'ordered_dantuo'
  zones: { label: string; fixed: number[]; pool: number[]; take: number }[]
}
export type Ticket = { main: number[]; extra: number[] }
export type DrawNumbers = Ticket & { special: number | null }
export type Draw = DrawNumbers & {
  game: Game
  issue: string
  date: string
  source: string
  prizes: Record<string, number>
  pool: number | null
  revision: number
  observedAt: string
}
export type Issue = {
  game: Game
  issue: string
  date: string
  drawAt: string
  cutoffAt: string
  freezeAt: string
}
export type GameOverview = {
  game: Game
  name: string
  source: string
  schedule: string
  latest: Draw | null
  next: Issue | null
  phase: 'frozen' | 'missed' | 'scheduled' | 'no-data'
  plays: Play[]
  defaultPlay: string
  drawCount: number
  drawRevisionCount: number
  archiveCount: number
  sync: { attemptedAt: string | null; succeededAt: string | null; error: string | null; changes: number }
}
export type Overview = { now: string; games: GameOverview[] }

export type Candidate = { number: number; rank: number; occurrences: number; votes?: number; score?: number }
type Retention<T> = { lowerCount: number; kept: number; independentKept?: number; alternative?: T }
export type Tier = {
  cost: number
  count: number
  kept: number
  zones: TicketStructure['zones']
  lowerSplit?: boolean
  independent?: Tier
  settlement: { wins: number; prize: number | null; lost: { ticket: Ticket; outcome: Outcome }[] } | null
}
export type TrialZone = {
  index: number
  locked?: number[]
  fixed: number[]
  models: { name: string; counted: boolean; rounds: { window: number; weight: number; fixed: number[] }[] }[]
  ranking: { number: number; support: number; points: number }[]
}
type TrialResult = {
  version: string
  changed: boolean
  bankers: { hits: number; total: number }
  wins: number
  positiveWins: number
}
export type Plan = {
  retention?: Retention<Plan>
  baseCount?: number
  play: string
  form: Form
  structure?: TicketStructure
  role: Role
  name: string
  version: string
  tickets: Ticket[]
  cost: number
  extraBudget?: boolean
  budgetLimits?: number[]
  presetLabel?: string
  reasons: string[]
  ticketReasons: string[]
  trace: {
    mainRanks?: Candidate[]; mainCutoff?: number; rankedCodes?: string[]; candidateCount?: number
    reverseOverlap?: number; expectedBestMain?: number; selectionOrder?: string[]; sampleSize?: number; referenceSum?: number
    digitScores?: { digitFrequency: number; sumBonus: number }[]
    positionScores?: { digit: number; score: number }[][]
    bankerTrial?: { version: string; zones: TrialZone[] }
    poolEvidence?: { label: string; picks: { number: number; banker: boolean; source: string }[] }[]
  }
}
export type SsqChoice = {
  form: Form; fixed: number; pool: number; blues: number; preset: boolean
  fourRed: number; allBankers: number | null; regularWin: number
}
export type BankerChoice = { sizes: string; label: string; count: number; allHit: number; anyHit: number }
export type Preview = { tier?: Tier; ssqChoices?: SsqChoice[]; bankerChoices?: BankerChoice[]; issue: Issue; inputIssue: string; plan: Plan; frozen: boolean }
export type ArchiveRow = {
  issue: string
  date: string
  frozenAt: string
  digest: string
  revision: number | null
  settled: boolean
  excluded: boolean
}
export type Outcome = { main: number; extra: number; grade: string | null; prize: number | null }
export type Diagnosis = { number: number | null; stage: string; detail: string }
export type PrizeGuide = { summary: string; note: string | null; source: string; tiers: { label: string; condition: string }[] }
export type PlanResult = {
  bankerTrial?: TrialResult
  retention?: Retention<PlanResult>
  play: string
  form: Form
  role: Role
  version: string
  cost: number
  prize: number | null
  wins: number
  bestMain: number
  bestExtra: number
  coveredMain: number
  coveredExtra: number
  outcomes: Outcome[]
  diagnoses: Diagnosis[]
}
export type ArchiveOption = BudgetOption & { play: string; form: Form; formLabel: string; zoneLabel?: string }
export type ArchiveDetail = {
  tier?: Tier
  archive: {
    capture: {
      issue: Issue
      frozenAt: string
      inputIssue: string
      inputDigest: string
      inputRevisions: Record<string, number>
      ruleVersion: string
      plans: Plan[]
    }
    digest: string
  }
  draw: Draw | null
  results: PlanResult[]
  explanations?: { play: string; form: Form; role: Role; cost: number; selectionOrder: string[]; diagnoses: Diagnosis[] | null }[]
  guides?: Record<string, PrizeGuide>
}
export type ReplayDetail = { tier?: Tier; inputIssue: string; draw: Draw; plan: Plan; result: PlanResult; guide: PrizeGuide }
export type ComparisonValue = {
  bankerTrial?: TrialResult
  bankers?: { total: number; hits: number }
  retention?: Retention<ComparisonValue>
  lowerWins?: number
  lowerPrize?: number
  positiveWins: number
  role: Role
  version: string
  wins: number
  cost: number
  prize: number | null
  bestMain: number
  bestExtra: number
  coveredMain: number
  ticketCount: number
}
export type ValidationStrategy = {
  role: 'primary' | 'challenger'
  winRate: number
  winRateDelta: number
  breakEvenRate: number | null
  breakEvenRateDelta: number | null
  meanNetDelta: number | null
  netDeltaWithoutLargest: number | null
  largestImpact: { issue: string; delta: number } | null
}
export type ValidationSegment = {
  issues: number
  firstIssue: string
  lastIssue: string
  payoutIssues: number
  randomWinRate: number
  randomBreakEvenRate: number | null
  strategies: ValidationStrategy[]
}
export type ReplayValidation = {
  randomRuns: number
  overall: ValidationSegment
  earlier: ValidationSegment | null
  later: ValidationSegment | null
}
export type Comparison = {
  historical: boolean
  qualified: number
  mixedVersions: boolean
  validation?: ReplayValidation
  rows: { issue: string; date: string; results: ComparisonValue[] }[]
  metrics: {
    role: Role
    version: string
    draws: number
    winIssues: number
    positiveWinIssues: number
    bankers?: { draws: number; total: number; hits: number; allHit: number; missed: number; positiveWins: number; zeroOnlyWins: number; breakEven: number }
    breakEvenIssues: number
    largestPeriodPrize: { issue: string; prize: number } | null
    largestTicketPrize: { issue: string; prize: number } | null
    cost: number
    prize: number
    pairedMeanDelta: number | null
    pairedInterval: [number, number] | null
  }[]
}
