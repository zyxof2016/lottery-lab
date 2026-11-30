export type Game = 'ssq' | 'dlt' | 'fc3d' | 'kl8' | 'pl3' | 'pl5' | 'qxc' | 'qlc'
export type Role = 'primary' | 'challenger' | 'baseline'
export type Page = 'home' | 'plan' | 'draws' | 'trends' | 'archives' | 'review'

export type Play = { id: string; label: string }
export type Ticket = { main: number[]; extra: number[] }
export type Draw = Ticket & {
  game: Game
  issue: string
  date: string
  source: string
  special: number | null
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
  archiveCount: number
  sync: { attemptedAt: string | null; succeededAt: string | null; error: string | null; changes: number }
}
export type Overview = { now: string; games: GameOverview[] }

export type Candidate = { number: number; rank: number; occurrences: number }
export type Plan = {
  play: string
  role: Role
  name: string
  version: string
  tickets: Ticket[]
  cost: number
  reasons: string[]
  ticketReasons: string[]
  trace: { mainRanks?: Candidate[]; mainCutoff?: number; candidateCount?: number }
}
export type Preview = { issue: Issue; inputIssue: string; plan: Plan; frozen: boolean }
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
export type PlanResult = {
  play: string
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
  diagnoses: { number: number | null; stage: string; detail: string }[]
}
export type ArchiveDetail = {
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
}
export type ComparisonValue = {
  role: Role
  version: string
  wins: number
  cost: number
  prize: number | null
  bestMain: number
}
export type Comparison = {
  historical: boolean
  qualified: number
  mixedVersions: boolean
  rows: { issue: string; date: string; results: ComparisonValue[] }[]
  metrics: {
    role: Role
    version: string
    draws: number
    winIssues: number
    cost: number
    prize: number
    pairedMeanDelta: number | null
    pairedInterval: [number, number] | null
  }[]
}
