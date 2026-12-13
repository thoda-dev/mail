import { describe, expect, it, vi } from 'vitest'
import { nextTick, ref } from 'vue'
import { dockBadge, useDockBadge } from '../app/composables/useDockBadge'

const badge = vi.hoisted(() => ({ counts: [] as (number | undefined)[] }))

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    setBadgeCount: async (count?: number) => {
      badge.counts.push(count)
    },
  }),
}))
vi.mock('~/utils/backend', () => ({ inTauri: true }))

describe('pastille du Dock', () => {
  it('compte les fils non lus de tous les comptes, rien sans non lu', () => {
    expect(dockBadge({ 1: 3, 2: 4 })).toBe(7)
    expect(dockBadge({ 1: 0 })).toBeUndefined()
    expect(dockBadge({})).toBeUndefined()
  })

  it('suit les non lus, sans rappel quand le total ne bouge pas', async () => {
    const perAccount = ref<Record<number, number>>({})
    useDockBadge(() => perAccount.value)
    perAccount.value = { 1: 2 }
    await nextTick()
    perAccount.value = { 1: 1, 2: 1 }
    await nextTick()
    perAccount.value = { 1: 0 }
    await nextTick()
    expect(badge.counts).toEqual([undefined, 2, undefined])
  })
})
