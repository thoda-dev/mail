import { describe, expect, it } from 'vitest'
import { effectScope, nextTick, reactive } from 'vue'
import { useBlockedImages } from '../app/composables/useBlockedImages'

describe('useBlockedImages', () => {
  it('compte les images chargées une à une, par document', async () => {
    const content = reactive({ blockedImages: 3, documents: { main: '<p>a</p>', quote: '<p>q</p>' } as Record<string, string | null> })
    const { blocked, loaded } = effectScope().run(() => useBlockedImages(() => content.blockedImages, () => content.documents))!
    loaded('main')
    loaded('quote')
    expect(blocked.value).toBe(1)

    // Contenu rechargé à l'identique : les documents affichés gardent leurs images chargées.
    content.documents = { main: '<p>a</p>', quote: '<p>q</p>' }
    await nextTick()
    expect(blocked.value).toBe(1)

    // Seule la citation est recréée : ses images redeviennent bloquées, pas celles du corps.
    content.documents = { main: '<p>a</p>', quote: '<p>q2</p>' }
    await nextTick()
    expect(blocked.value).toBe(2)
  })
})
