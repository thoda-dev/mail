import { describe, expect, it } from 'vitest'
import { effectScope, nextTick, ref } from 'vue'
import { useOpenedOnce } from '../app/composables/useOpenedOnce'

describe('useOpenedOnce', () => {
  it('reste vrai une fois la partie ouverte, même repliée ensuite', async () => {
    const open = ref(false)
    const opened = effectScope().run(() => useOpenedOnce(() => open.value))!
    expect(opened.value).toBe(false)
    open.value = true
    await nextTick()
    expect(opened.value).toBe(true)
    open.value = false
    await nextTick()
    expect(opened.value).toBe(true)
  })

  it('part de l’état ouvert d’une partie visible d’emblée', () => {
    const opened = effectScope().run(() => useOpenedOnce(() => true))!
    expect(opened.value).toBe(true)
  })
})
