<script setup lang="ts">
/**
 * HTML d'un message dans une iframe sandboxée : aucun script n'y tourne (pas d'`allow-scripts`), la CSP du document fixe ce qui peut se charger.
 * `allow-same-origin` sert seulement à mesurer sa hauteur et à ouvrir ses liens dans le navigateur.
 */
import { commands } from '~/bindings'

const props = defineProps<{ html: string }>()
const emit = defineEmits<{ imageLoaded: [] }>()

const frame = ref<HTMLIFrameElement>()
const height = ref(0)
let observer: ResizeObserver | undefined

function onLoad() {
  const doc = frame.value?.contentDocument
  if (!doc) return
  const fit = () => {
    const el = frame.value
    if (!el) return
    // La hauteur du document ne descend pas sous celle de l'iframe : on la mesure iframe repliée, pour qu'elle puisse diminuer après un élargissement.
    el.style.height = '0px'
    const measured = Math.ceil(doc.documentElement.scrollHeight)
    el.style.height = `${measured}px`
    height.value = measured
  }
  fit()
  observer?.disconnect()
  // Les images chargées après coup changent la hauteur.
  observer = new ResizeObserver(fit)
  observer.observe(doc.body)
  relayKeys(doc, document)
  const load = async (placeholder: HTMLElement) => {
    if (await loadPlaceholder(placeholder, url => commands.remoteImage(url), () => frame.value?.contentDocument === doc)) emit('imageLoaded')
  }
  doc.addEventListener('keydown', (event) => {
    const placeholder = (event.target as Element | null)?.closest<HTMLElement>('[data-thoda-src]')
    if (!placeholder || (event.key !== 'Enter' && event.key !== ' ')) return
    event.preventDefault()
    void load(placeholder)
  })
  doc.addEventListener('click', (event) => {
    // Une image bloquée se charge au clic, même dans un lien.
    const placeholder = (event.target as Element | null)?.closest<HTMLElement>('[data-thoda-src]')
    if (placeholder) {
      event.preventDefault()
      void load(placeholder)
      return
    }
    const link = (event.target as Element | null)?.closest('a[href]')
    if (!link) return
    event.preventDefault()
    const url = externalUrl(link.getAttribute('href') ?? '')
    if (url) void openExternal(url)
  })
}

watch(() => props.html, () => {
  height.value = 0
})

onBeforeUnmount(() => observer?.disconnect())
</script>

<template>
  <iframe
    ref="frame"
    :srcdoc="html"
    sandbox="allow-same-origin"
    referrerpolicy="no-referrer"
    title="Contenu du message"
    class="block w-full rounded-md border-0 bg-white"
    :style="{ height: `${height || 80}px` }"
    @load="onLoad"
  />
</template>
