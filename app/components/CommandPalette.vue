<script setup lang="ts">
import type { CommandPaletteGroup, CommandPaletteItem } from '@nuxt/ui'

const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ about: [] }>()

const mail = useMailStore()
const colorMode = useColorMode()
const updates = useUpdates()

function run(action: () => unknown) {
  return () => {
    open.value = false
    action()
  }
}

// La recherche de mails (FTS5, opérateurs de:, dans:, compte:) arrive au jalon 5.
const groups = computed<CommandPaletteGroup<CommandPaletteItem>[]>(() => [
  {
    id: 'theme',
    label: 'Thème',
    items: [
      { label: 'Thème : clair', icon: 'i-lucide-sun', onSelect: run(() => { colorMode.preference = 'light' }) },
      { label: 'Thème : sombre', icon: 'i-lucide-moon', onSelect: run(() => { colorMode.preference = 'dark' }) },
      { label: 'Thème : système', icon: 'i-lucide-monitor', onSelect: run(() => { colorMode.preference = 'system' }) },
    ],
  },
  {
    id: 'app',
    label: 'Application',
    items: [
      { label: 'Rechercher des mises à jour', icon: 'i-lucide-refresh-cw', onSelect: run(updates.check) },
      { label: 'À propos de Thoda Mail', icon: 'i-lucide-info', onSelect: run(() => emit('about')) },
      mail.prefs.updateChannel === 'stable'
        ? { label: 'Recevoir les versions bêta', icon: 'i-lucide-flask-conical', onSelect: run(() => mail.savePrefs({ updateChannel: 'beta' })) }
        : { label: 'Revenir aux versions stables', icon: 'i-lucide-shield-check', onSelect: run(() => mail.savePrefs({ updateChannel: 'stable' })) },
    ],
  },
  {
    id: 'demo',
    label: 'Démonstration',
    items: mail.hasDemo
      ? [{ label: 'Retirer les données de démonstration', icon: 'i-lucide-trash', onSelect: run(mail.clearDemo) }]
      : [{ label: 'Charger les données de démonstration', icon: 'i-lucide-sparkles', onSelect: run(mail.loadDemo) }],
  },
])
</script>

<template>
  <UModal
    v-model:open="open"
    :ui="{ content: 'top-24 translate-y-0 sm:max-w-[560px]' }"
    title="Palette de commandes"
    description="Rechercher une commande"
  >
    <template #content>
      <UCommandPalette
        :groups="groups"
        placeholder="Rechercher une commande…"
        class="max-h-[520px]"
        @update:open="open = $event"
      />
    </template>
  </UModal>
</template>
