<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { Security, ServerConfig } from '~/bindings'

/** Champs d'un serveur (réception ou envoi), modifiés en place. */
const server = defineModel<ServerConfig>('server', { required: true })
defineProps<{ title: string, disabled?: boolean }>()

const { t } = useI18n()

const securityItems = computed<{ label: string, value: Security }[]>(() => [
  { label: 'TLS', value: 'tls' },
  { label: 'STARTTLS', value: 'starttls' },
  { label: t('accounts.add.securityNone'), value: 'none' },
])
</script>

<template>
  <div class="flex flex-col gap-3">
    <p class="text-xs font-semibold uppercase text-muted">
      {{ title }}
    </p>
    <div class="grid grid-cols-[1fr_6rem] gap-2">
      <UFormField :label="t('accounts.add.server')">
        <UInput
          v-model="server.host"
          :disabled="disabled"
          class="w-full"
        />
      </UFormField>
      <UFormField :label="t('accounts.add.port')">
        <UInput
          v-model.number="server.port"
          type="number"
          :disabled="disabled"
          class="w-full"
        />
      </UFormField>
    </div>
    <div class="grid grid-cols-2 gap-2">
      <UFormField :label="t('accounts.add.encryption')">
        <USelect
          v-model="server.security"
          :items="securityItems"
          :disabled="disabled"
          class="w-full"
        />
      </UFormField>
      <UFormField :label="t('accounts.add.username')">
        <UInput
          v-model="server.username"
          :disabled="disabled"
          class="w-full"
        />
      </UFormField>
    </div>
    <p
      v-if="server.certificate"
      class="flex items-center gap-1.5 text-xs text-muted"
    >
      <UIcon
        name="i-lucide-shield-check"
        class="size-3.5 shrink-0"
      />
      <span class="truncate">{{ t('accounts.add.localCertificate', { fingerprint: server.certificate.slice(0, 16) }) }}</span>
    </p>
  </div>
</template>
