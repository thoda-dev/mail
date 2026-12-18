<script setup lang="ts">
import { useI18n } from 'vue-i18n'

/** Signature HTML d'un compte, avec son aperçu. Enregistrée au fil de la saisie, et en quittant le compte ou la fenêtre. */
const props = defineProps<{ accountId: number }>()

const { t } = useI18n()
const { html, preview, error, ready, loadError, edit, load, commit } = useSignatureEditor()

// Le changement de compte enregistre la saisie en cours puis charge sa signature.
watch(() => props.accountId, id => void load(id), { immediate: true })
onBeforeUnmount(() => void commit())
</script>

<template>
  <div class="flex flex-col gap-3">
    <p class="text-sm text-muted">
      {{ t('composer.signature.description') }}
    </p>
    <UTextarea
      :model-value="html"
      :disabled="!ready"
      :rows="6"
      autoresize
      :maxrows="14"
      placeholder="<p><b>Thomas</b><br>thoda.dev</p>"
      :aria-label="t('composer.signature.htmlLabel')"
      class="w-full"
      :ui="{ base: 'font-mono text-[13px]' }"
      @update:model-value="edit"
    />
    <div
      v-if="loadError"
      class="flex items-center gap-2 text-xs text-error"
    >
      <span class="flex-1">{{ t('composer.signature.loadFailed', { error: loadError }) }}</span>
      <UButton
        :label="t('common.retry')"
        color="neutral"
        variant="outline"
        size="xs"
        @click="load(accountId)"
      />
    </div>
    <p
      v-if="error"
      class="text-xs text-error"
    >
      {{ error }}
    </p>
    <div
      v-if="!loadError"
      class="flex flex-col gap-1.5"
    >
      <span class="text-xs font-semibold text-muted">{{ t('composer.signature.preview') }}</span>
      <MessageFrame
        v-if="preview"
        :html="preview"
      />
      <p
        v-else
        class="rounded-md border border-dashed border-default p-4 text-center text-sm text-muted"
      >
        {{ t('composer.signature.none') }}
      </p>
    </div>
  </div>
</template>
