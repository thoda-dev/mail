import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useSignatureEditor } from '../app/composables/useSignatureEditor'

const backend = vi.hoisted(() => ({
  signatures: new Map<number, string>(),
  writes: [] as [number, string][],
  unreadable: new Set<number>(),
}))

vi.mock('~/bindings', () => ({
  commands: {
    accountSignature: async (id: number) => {
      if (backend.unreadable.has(id)) throw new Error('base occupée')
      return backend.signatures.get(id) ?? null
    },
    setAccountSignature: async (id: number, html: string) => {
      await new Promise(resolve => setTimeout(resolve, 50))
      backend.writes.push([id, html])
      backend.signatures.set(id, html)
      return null
    },
    signaturePreview: async (html: string) => `<doc>${html}</doc>`,
  },
}))

describe('useSignatureEditor', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    backend.signatures = new Map([[1, 'Un'], [2, 'Deux'], [3, 'Trois']])
    backend.writes = []
    backend.unreadable = new Set()
  })
  afterEach(() => vi.useRealTimers())

  it('enregistre la saisie au fil de l’eau, pour le compte affiché', async () => {
    const editor = useSignatureEditor()
    await editor.load(1)
    expect(editor.html.value).toBe('Un')
    editor.edit('Un modifié')
    await vi.runAllTimersAsync()
    expect(backend.writes).toEqual([[1, 'Un modifié']])
    expect(editor.preview.value).toBe('<doc>Un modifié</doc>')
  })

  it('deux changements de compte rapprochés ne perdent pas la modification', async () => {
    const editor = useSignatureEditor()
    await editor.load(1)
    editor.edit('Un modifié')
    const toTwo = editor.load(2)
    const toThree = editor.load(3)
    await vi.runAllTimersAsync()
    await Promise.all([toTwo, toThree])
    expect(backend.writes).toEqual([[1, 'Un modifié']])
    expect(backend.signatures.get(2)).toBe('Deux')
    expect(editor.html.value).toBe('Trois')
  })

  it('une saisie faite pendant un changement de compte ne s’enregistre nulle part', async () => {
    const editor = useSignatureEditor()
    await editor.load(1)
    const toTwo = editor.load(2)
    expect(editor.loading.value).toBe(true)
    editor.edit('tapé trop tôt')
    expect(editor.html.value).toBe('Un', 'rien ne s’affiche qui serait perdu')
    await vi.runAllTimersAsync()
    await toTwo
    expect(editor.loading.value).toBe(false)
    expect(backend.writes).toEqual([])
    expect(editor.html.value).toBe('Deux')
  })

  it('une signature illisible n’est pas prise pour une signature vide', async () => {
    const editor = useSignatureEditor()
    backend.unreadable.add(2)
    await editor.load(2)
    expect(editor.ready.value).toBe(false)
    expect(editor.loadError.value).toContain('base occupée')
    editor.edit('écrasée ?')
    await vi.runAllTimersAsync()
    expect(backend.writes).toEqual([])
    expect(backend.signatures.get(2)).toBe('Deux')

    backend.unreadable.clear()
    await editor.load(2)
    expect(editor.ready.value).toBe(true)
    expect(editor.loadError.value).toBeNull()
    expect(editor.html.value).toBe('Deux')
  })

  it('un compte sans signature s’édite normalement', async () => {
    const editor = useSignatureEditor()
    await editor.load(4)
    expect(editor.ready.value).toBe(true)
    expect(editor.html.value).toBe('')
  })

  it('à la fermeture, enregistre tout de suite', async () => {
    const editor = useSignatureEditor()
    await editor.load(2)
    editor.edit('Deux modifié')
    const closing = editor.commit()
    await vi.advanceTimersByTimeAsync(60)
    await closing
    expect(backend.writes).toEqual([[2, 'Deux modifié']])
  })
})
