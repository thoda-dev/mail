<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { OauthProvider } from '~/bindings'

/** Pendant que la page du fournisseur est ouverte dans le navigateur. */
defineProps<{ provider: OauthProvider }>()
const emit = defineEmits<{ cancel: [] }>()
const { t } = useI18n()
</script>

<template>
  <div
    class="flex items-center gap-3 rounded-lg border border-default p-3 text-sm"
    role="status"
  >
    <UIcon
      name="i-lucide-loader-circle"
      class="size-4 shrink-0 animate-spin text-muted"
    />
    <div class="min-w-0 flex-1">
      <p class="font-medium">
        {{ t('accounts.oauth.waiting', { provider: oauthName(provider) }) }}
      </p>
      <p class="text-muted">
        {{ t('accounts.oauth.waitingHelp') }}
      </p>
    </div>
    <UButton
      :label="t('common.cancel')"
      size="xs"
      color="neutral"
      variant="ghost"
      @click="emit('cancel')"
    />
  </div>
</template>
