<script setup lang="ts">
import { useI18n } from 'vue-i18n'

/** Confirmation d'une action, ouverte par `useConfirm`. Entrée confirme, Échap annule. */
defineProps<{
  title: string
  description: string
  confirmLabel: string
  color?: 'primary' | 'error'
}>()
const { t } = useI18n()
const emit = defineEmits<{ close: [confirmed: boolean] }>()

const confirmButton = useTemplateRef<{ $el: HTMLElement }>('confirmButton')
/** Le focus va au bouton de confirmation, pas au premier bouton (Annuler) : Entrée confirme. */
function focusConfirm(event: Event) {
  event.preventDefault()
  confirmButton.value?.$el.focus()
}
</script>

<template>
  <UModal
    :title="title"
    :close="false"
    :ui="{ content: 'sm:max-w-md' }"
    :content="{ onOpenAutoFocus: focusConfirm }"
    @update:open="(open: boolean) => { if (!open) emit('close', false) }"
  >
    <template #body>
      <p class="text-sm">
        {{ description }}
      </p>
    </template>
    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton
          :label="t('common.cancel')"
          color="neutral"
          variant="ghost"
          @click="emit('close', false)"
        />
        <UButton
          ref="confirmButton"
          :label="confirmLabel"
          :color="color ?? 'primary'"
          @click="emit('close', true)"
        />
      </div>
    </template>
  </UModal>
</template>
