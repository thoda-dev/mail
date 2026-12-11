import { describe, expect, it, vi } from 'vitest'

vi.mock('~/components/ConfirmDialog.vue', () => ({ default: { name: 'ConfirmDialog' } }))

/** Comme `useOverlay` : une fenêtre, ses résolveurs, `close` les résout tous. */
const overlay = vi.hoisted(() => ({ created: 0, resolvers: [] as ((value: unknown) => void)[], props: [] as unknown[] }))
const close = (value: unknown) => overlay.resolvers.splice(0).forEach(resolve => resolve(value))
vi.stubGlobal('useOverlay', () => ({
  create: () => {
    overlay.created++
    return {
      open: (props: unknown) => {
        overlay.props.push(props)
        return new Promise(resolve => overlay.resolvers.push(resolve))
      },
      close,
    }
  },
}))

const props = (title: string) => ({ title, description: '…', confirmLabel: 'OK' })

describe('useConfirm', () => {
  it('toutes les cartes partagent une seule fenêtre de confirmation', async () => {
    const { useConfirm } = await import('../app/composables/useConfirm')
    const asks = [useConfirm(), useConfirm(), useConfirm()]
    expect(overlay.created).toBe(1)

    const first = asks[0]!(props('Archiver ?'))
    close(true)
    await expect(first).resolves.toBe(true)
    const second = asks[2]!(props('Spam ?'))
    close(undefined)
    await expect(second).resolves.toBe(false)
    expect(overlay.created).toBe(1)
  })

  it('une nouvelle demande annule la précédente, qui n’est plus affichée', async () => {
    const { useConfirm } = await import('../app/composables/useConfirm')
    const confirm = useConfirm()
    const archive = confirm(props('Archiver ?'))
    const block = confirm(props('Bloquer ?'))
    await expect(archive).resolves.toBe(false)
    // La première, annulée, ne doit pas faire oublier la seconde, toujours affichée.
    const spam = confirm(props('Spam ?'))
    await expect(block).resolves.toBe(false)
    close(true)
    await expect(spam).resolves.toBe(true)
  })
})
