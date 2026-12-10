// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest'
import { loadPlaceholder } from '../app/utils/remoteImage'

function placeholder() {
  const message = document.implementation.createHTMLDocument('message')
  message.body.innerHTML = '<p><span class="thoda-image" data-thoda-src="https://img.fr/a.png" data-thoda-alt="Logo" data-thoda-width="300" data-thoda-height="">img.fr</span><span class="thoda-image" data-thoda-src="https://img.fr/b.png">autre</span></p>'
  return { message, first: message.querySelector<HTMLElement>('[data-thoda-src]')! }
}

describe('loadPlaceholder', () => {
  it('met l’image chargée à la place de son emplacement, et seulement celle-là', async () => {
    const { message, first } = placeholder()
    const asked: string[] = []
    const loaded = await loadPlaceholder(first, async (url) => {
      asked.push(url)
      return 'data:image/png;base64,AAAA'
    })
    expect(loaded).toBe(true)
    expect(asked).toEqual(['https://img.fr/a.png'])
    const img = message.querySelector('img')!
    expect(img.getAttribute('src')).toBe('data:image/png;base64,AAAA')
    expect(img.getAttribute('alt')).toBe('Logo')
    expect(img.getAttribute('width')).toBe('300')
    expect(img.hasAttribute('height')).toBe(false)
    expect(message.querySelectorAll('[data-thoda-src]')).toHaveLength(1)
  })

  it('rend à l’image chargée son style et ses classes', async () => {
    const message = document.implementation.createHTMLDocument('message')
    message.body.innerHTML = '<span class="thoda-image hero" style="width:100%;min-height:96px" data-thoda-src="https://img.fr/a.png" data-thoda-style="width:100%;height:auto" data-thoda-class="hero">img.fr</span>'
    await loadPlaceholder(message.querySelector<HTMLElement>('[data-thoda-src]')!, async () => 'data:image/png;base64,AAAA')
    const img = message.querySelector('img')!
    expect(img.getAttribute('style')).toBe('width:100%;height:auto')
    expect(img.getAttribute('class')).toBe('hero')
  })

  it('garde l’emplacement et dit pourquoi quand le chargement échoue', async () => {
    const { first } = placeholder()
    const loaded = await loadPlaceholder(first, async () => {
      throw new Error('Ce n’est pas une image.')
    })
    expect(loaded).toBe(false)
    expect(first.isConnected).toBe(true)
    expect(first.title).toContain('pas une image')
    expect(first.hasAttribute('data-thoda-loading')).toBe(false)
  })

  it('ne signale rien quand le document a été remplacé pendant le chargement', async () => {
    const { first } = placeholder()
    let shown = true
    const loading = loadPlaceholder(first, async () => {
      shown = false
      return 'data:image/png;base64,AAAA'
    }, () => shown)
    expect(await loading).toBe(false)
  })

  it('ne relance pas un chargement en cours', async () => {
    const { first } = placeholder()
    let calls = 0
    const slow = async () => {
      calls++
      await new Promise(resolve => setTimeout(resolve, 5))
      return 'data:image/png;base64,AAAA'
    }
    const loads = await Promise.all([loadPlaceholder(first, slow), loadPlaceholder(first, slow)])
    expect(loads).toEqual([true, false])
    expect(calls).toBe(1)
  })
})
