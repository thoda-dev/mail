<script setup lang="ts">
import { useI18n } from 'vue-i18n'

/**
 * HTML d'un message dans une iframe sandboxée : aucun script n'y tourne (pas d'`allow-scripts`), la CSP du document fixe ce qui peut se charger.
 * `allow-same-origin` sert seulement à mesurer sa hauteur. Un lien demande une nouvelle fenêtre (`allow-popups`, `<base target="_blank">`) : l'appli la refuse et ouvre l'adresse dans le navigateur.
 * WebKit ne déclenche pas les écouteurs posés sur un document sans scripts : un clic ne peut pas être intercepté ici.
 */
const props = defineProps<{ html: string }>()

const { t } = useI18n()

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
    sandbox="allow-same-origin allow-popups"
    referrerpolicy="no-referrer"
    :title="t('reader.message.frameTitle')"
    class="block w-full rounded-md border-0 bg-white"
    :style="{ height: `${height || 80}px` }"
    @load="onLoad"
  />
</template>
