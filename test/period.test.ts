import { describe, expect, it } from 'vitest'
import { setLang } from '../app/i18n'
import { countLabel, monthsBefore, newerPeriod, olderMonths, olderPeriod, periodBounds, periodDays, periodSpan, shownMonths } from '../app/utils/period'

const now = new Date(2026, 11, 19, 14, 32) // samedi 19 décembre 2026
const at = (y: number, m: number, d: number) => new Date(y, m, d).getTime() / 1000

describe('periodBounds', () => {
  it('prend les 30 derniers jours depuis minuit, sans fin', () => {
    expect(periodBounds({ kind: 'recent' }, now)).toEqual({ since: at(2026, 10, 19), until: null })
  })

  it('borne un mois, une année et une plage au jour près', () => {
    expect(periodBounds({ kind: 'month', year: 2026, month: 2 }, now)).toEqual({ since: at(2026, 1, 1), until: at(2026, 2, 1) })
    expect(periodBounds({ kind: 'month', year: 2025, month: 12 }, now)).toEqual({ since: at(2025, 11, 1), until: at(2026, 0, 1) })
    expect(periodBounds({ kind: 'year', year: 2025 }, now)).toEqual({ since: at(2025, 0, 1), until: at(2026, 0, 1) })
    expect(periodBounds({ kind: 'range', from: '2026-11-03', to: '2026-12-19' }, now)).toEqual({ since: at(2026, 10, 3), until: at(2026, 11, 20) })
    expect(periodBounds({ kind: 'all' }, now)).toEqual({ since: null, until: null })
  })
})

describe('monthsBefore', () => {
  it('garde le jour quand il existe dans le mois visé', () => {
    expect(monthsBefore(now, 3)).toEqual(new Date(2026, 8, 19))
    expect(monthsBefore(new Date(2027, 1, 10), 6)).toEqual(new Date(2026, 7, 10))
  })

  it('ramène au dernier jour d’un mois plus court', () => {
    expect(monthsBefore(new Date(2026, 4, 31), 3)).toEqual(new Date(2026, 1, 28))
    expect(monthsBefore(new Date(2028, 4, 31), 3)).toEqual(new Date(2028, 1, 29))
    expect(monthsBefore(new Date(2026, 7, 31), 6)).toEqual(new Date(2026, 1, 28))
    expect(monthsBefore(new Date(2026, 9, 31), 1)).toEqual(new Date(2026, 8, 30))
  })
})

describe('shownMonths', () => {
  it('propose les 11 mois avant le mois en cours', () => {
    const months = shownMonths(now)
    expect(months).toHaveLength(11)
    expect(months[0]).toEqual({ year: 2026, month: 1 })
    expect(months.at(-1)).toEqual({ year: 2026, month: 11 })
  })

  it('remonte dans l’année d’avant en début d’année', () => {
    const months = shownMonths(new Date(2027, 2, 5))
    expect(months[0]).toEqual({ year: 2026, month: 4 })
    expect(months.at(-1)).toEqual({ year: 2027, month: 2 })
  })
})

describe('olderPeriod et newerPeriod', () => {
  it('passent des 30 derniers jours au mois d’avant, et reviennent', () => {
    expect(olderPeriod({ kind: 'recent' }, now)).toEqual({ kind: 'month', year: 2026, month: 11 })
    expect(newerPeriod({ kind: 'month', year: 2026, month: 11 }, now)).toEqual({ kind: 'recent' })
    expect(newerPeriod({ kind: 'recent' }, now)).toBeNull()
  })

  it('changent d’année entre décembre et janvier', () => {
    expect(olderPeriod({ kind: 'month', year: 2026, month: 1 }, now)).toEqual({ kind: 'month', year: 2025, month: 12 })
    expect(newerPeriod({ kind: 'month', year: 2025, month: 12 }, now)).toEqual({ kind: 'month', year: 2026, month: 1 })
  })

  it('vont d’année en année, l’année en cours revenant aux 30 derniers jours', () => {
    expect(olderPeriod({ kind: 'year', year: 2025 }, now)).toEqual({ kind: 'year', year: 2024 })
    expect(newerPeriod({ kind: 'year', year: 2024 }, now)).toEqual({ kind: 'year', year: 2025 })
    expect(newerPeriod({ kind: 'year', year: 2025 }, now)).toEqual({ kind: 'recent' })
  })

  it('ne bougent pas une plage choisie', () => {
    const range = { kind: 'range', from: '2026-11-03', to: '2026-12-19' } as const
    expect(olderPeriod(range, now)).toBeNull()
    expect(newerPeriod(range, now)).toBeNull()
  })
})

describe('olderMonths', () => {
  it('range par année les mois plus anciens que la barre', () => {
    const months = [
      { year: 2026, month: 12, count: 4 },
      { year: 2026, month: 1, count: 3 },
      { year: 2025, month: 12, count: 2 },
      { year: 2025, month: 3, count: 1 },
      { year: 2023, month: 6, count: 5 },
    ]
    expect(olderMonths(months, now)).toEqual([
      { year: 2025, months: [months[2], months[3]] },
      { year: 2023, months: [months[4]] },
    ])
  })
})

describe('textes', () => {
  it('décrit la période et compte ses lignes', () => {
    setLang('fr')
    expect(periodSpan({ kind: 'recent' }, now)).toBe('du 19 nov. au 19 déc.')
    expect(periodSpan({ kind: 'month', year: 2026, month: 11 }, now)).toBe('novembre 2026')
    expect(periodSpan({ kind: 'range', from: '2025-12-01', to: '2026-01-15' }, now)).toBe('du 1 déc. 2025 au 15 janv.')
    expect(periodSpan({ kind: 'all' }, now)).toBe('toutes les dates')
    expect(countLabel(1, 'threads')).toBe('1 fil')
    expect(countLabel(1380, 'lines')).toBe(`${new Intl.NumberFormat('fr-FR').format(1380)} messages`)
  })

  it('donne au calendrier les jours de la période', () => {
    expect(periodDays({ kind: 'month', year: 2026, month: 2 }, now)).toEqual({ from: '2026-02-01', to: '2026-02-28' })
    expect(periodDays({ kind: 'recent' }, now)).toEqual({ from: '2026-11-19', to: '2026-12-19' })
    expect(periodDays({ kind: 'all' }, now)).toBeNull()
  })
})
