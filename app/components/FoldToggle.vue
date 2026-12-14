<script setup lang="ts">
/** Pastille qui replie ou déplie une partie d'un message (historique cité, transfert, signature). */
import { useI18n } from 'vue-i18n'

defineProps<{ label: string, open: boolean }>()
const { t } = useI18n()
defineEmits<{ toggle: [] }>()
</script>

<template>
  <button
    type="button"
    class="mt-2.5 flex max-w-full items-center gap-2 rounded-full border border-default bg-elevated px-2.5 py-1 text-xs text-muted hover:text-default"
    :aria-expanded="open"
    @click="$emit('toggle')"
  >
    <span class="font-bold tracking-widest">···</span>
    <span class="truncate">{{ label }}</span>
    <span class="shrink-0 font-medium text-primary">{{ open ? t('app.fold.hide') : t('app.fold.show') }}</span>
  </button>
</template>
