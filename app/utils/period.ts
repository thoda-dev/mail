import { intlLocale, t } from '~/i18n'

/** Période de la liste : les 30 derniers jours glissants, un mois, une année, une plage de jours (bornes incluses, `AAAA-MM-JJ`) ou tout. */
export type Period
  = | { kind: 'recent' }
    | { kind: 'month', year: number, month: number }
    | { kind: 'year', year: number }
    | { kind: 'range', from: string, to: string }
    | { kind: 'all' }

/** Mois de 1 à 12. */
export type Month = { year: number, month: number }

export const RECENT_DAYS = 30
/** Mois proposés directement dans la barre, avant le mois en cours que couvrent les 30 derniers jours. */
export const SHOWN_MONTHS = 11

const seconds = (date: Date) => Math.floor(date.getTime() / 1000)

export function capitalize(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1)
}

/** Jour local d'une date, au format `AAAA-MM-JJ`. */
export function dayKey(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}

function parseDay(day: string): Date {
  const [year, month, date] = day.split('-').map(Number)
  return new Date(year!, month! - 1, date)
}

/** Le même jour `months` mois plus tôt, ramené au dernier jour du mois s'il n'y existe pas (31 mai → 28 février). */
export function monthsBefore(date: Date, months: number): Date {
  const lastDay = new Date(date.getFullYear(), date.getMonth() - months + 1, 0).getDate()
  return new Date(date.getFullYear(), date.getMonth() - months, Math.min(date.getDate(), lastDay))
}

/** Bornes de la période en secondes Unix, heure locale : début inclus, fin exclue, null sans borne. */
export function periodBounds(period: Period, now: Date): { since: number | null, until: number | null } {
  switch (period.kind) {
    case 'recent':
      // Jusqu'à aucune borne : un message daté dans le futur reste visible.
      return { since: seconds(new Date(now.getFullYear(), now.getMonth(), now.getDate() - RECENT_DAYS)), until: null }
    case 'month':
      return { since: seconds(new Date(period.year, period.month - 1, 1)), until: seconds(new Date(period.year, period.month, 1)) }
    case 'year':
      return { since: seconds(new Date(period.year, 0, 1)), until: seconds(new Date(period.year + 1, 0, 1)) }
    case 'range': {
      const to = parseDay(period.to)
      return { since: seconds(parseDay(period.from)), until: seconds(new Date(to.getFullYear(), to.getMonth(), to.getDate() + 1)) }
    }
    case 'all':
      return { since: null, until: null }
  }
}

/** Mois de la barre, du plus ancien au plus récent. */
export function shownMonths(now: Date): Month[] {
  return Array.from({ length: SHOWN_MONTHS }, (_, i) => {
    const first = new Date(now.getFullYear(), now.getMonth() - SHOWN_MONTHS + i, 1)
    return { year: first.getFullYear(), month: first.getMonth() + 1 }
  })
}

export function sameMonth(a: Month, b: Month): boolean {
  return a.year === b.year && a.month === b.month
}

function monthAt(year: number, month: number): Month {
  const first = new Date(year, month - 1, 1)
  return { year: first.getFullYear(), month: first.getMonth() + 1 }
}

/** Période d'avant (flèche ‹) ; aucune pour une plage ou tout. */
export function olderPeriod(period: Period, now: Date): Period | null {
  switch (period.kind) {
    case 'recent':
      return { kind: 'month', ...monthAt(now.getFullYear(), now.getMonth()) }
    case 'month':
      return { kind: 'month', ...monthAt(period.year, period.month - 1) }
    case 'year':
      return { kind: 'year', year: period.year - 1 }
    default:
      return null
  }
}

/** Période d'après (flèche ›) : le mois en cours et l'année en cours reviennent aux 30 derniers jours. */
export function newerPeriod(period: Period, now: Date): Period | null {
  switch (period.kind) {
    case 'month': {
      const next = monthAt(period.year, period.month + 1)
      const current = { year: now.getFullYear(), month: now.getMonth() + 1 }
      return next.year * 12 + next.month >= current.year * 12 + current.month ? { kind: 'recent' } : { kind: 'month', ...next }
    }
    case 'year':
      return period.year + 1 >= now.getFullYear() ? { kind: 'recent' } : { kind: 'year', year: period.year + 1 }
    default:
      return null
  }
}

/** « Janv. » dans la barre, « novembre 2026 » dans une phrase, « Novembre 2026 » seul. */
export function monthLabel({ year, month }: Month, style: 'short' | 'long' | 'title'): string {
  const date = new Date(year, month - 1, 1)
  if (style === 'short') return capitalize(date.toLocaleDateString(intlLocale(), { month: 'short' }))
  const long = date.toLocaleDateString(intlLocale(), { month: 'long', year: 'numeric' })
  return style === 'title' ? capitalize(long) : long
}

/** « 1 380 fils », ou des messages en mode Lignes. */
export function countLabel(n: number, mode: 'threads' | 'lines'): string {
  return t(mode === 'lines' ? 'list.period.lines' : 'list.period.threads', { n: new Intl.NumberFormat(intlLocale()).format(n) }, n)
}

/** Premier et dernier jour de la période, pour le calendrier ; null pour tout. */
export function periodDays(period: Period, now: Date): { from: string, to: string } | null {
  switch (period.kind) {
    case 'recent':
      return { from: dayKey(new Date(now.getFullYear(), now.getMonth(), now.getDate() - RECENT_DAYS)), to: dayKey(now) }
    case 'month':
      return { from: dayKey(new Date(period.year, period.month - 1, 1)), to: dayKey(new Date(period.year, period.month, 0)) }
    case 'year':
      return { from: dayKey(new Date(period.year, 0, 1)), to: dayKey(new Date(period.year, 11, 31)) }
    case 'range':
      return { from: period.from, to: period.to }
    case 'all':
      return null
  }
}

function dayLabel(date: Date, now: Date): string {
  return date.toLocaleDateString(intlLocale(), {
    day: 'numeric',
    month: 'short',
    year: date.getFullYear() === now.getFullYear() ? undefined : 'numeric',
  })
}

/** Ce que couvre la période, après le nombre de lignes : « du 19 nov. au 19 déc. », « novembre 2026 »… */
export function periodSpan(period: Period, now: Date): string {
  switch (period.kind) {
    case 'recent':
      return t('list.period.span', { from: dayLabel(new Date(now.getFullYear(), now.getMonth(), now.getDate() - RECENT_DAYS), now), to: dayLabel(now, now) })
    case 'month':
      return monthLabel(period, 'long')
    case 'year':
      return String(period.year)
    case 'range':
      return period.from === period.to
        ? dayLabel(parseDay(period.from), now)
        : t('list.period.span', { from: dayLabel(parseDay(period.from), now), to: dayLabel(parseDay(period.to), now) })
    case 'all':
      return t('list.period.allDates')
  }
}

/** Les mois plus anciens que ceux de la barre, par année, du plus récent au plus ancien. */
export function olderMonths<T extends Month>(months: T[], now: Date): { year: number, months: T[] }[] {
  const first = shownMonths(now)[0]!
  const years: { year: number, months: T[] }[] = []
  for (const month of months) {
    if (month.year * 12 + month.month >= first.year * 12 + first.month) continue
    const last = years.at(-1)
    if (last?.year === month.year) last.months.push(month)
    else years.push({ year: month.year, months: [month] })
  }
  return years
}
