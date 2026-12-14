<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { Security, ServerConfig } from '~/bindings'

const open = defineModel<boolean>('open', { default: false })
const { t } = useI18n()
const toast = useToast()

const { email, password, displayName, busy, error, oauthOnly, config, source, editServers, canSubmit, submit } = useAddAccount(
  open,
  address => toast.add({ title: t('accounts.add.added'), description: t('accounts.add.syncing', { address }), icon: 'i-lucide-check' }),
)

const securityItems = computed<{ label: string, value: Security }[]>(() => [
  { label: 'TLS', value: 'tls' },
  { label: 'STARTTLS', value: 'starttls' },
  { label: t('accounts.add.securityNone'), value: 'none' },
])

function describe(server: ServerConfig) {
  const security = securityItems.value.find(s => s.value === server.security)?.label ?? server.security
  return `${server.host}:${server.port} · ${security}`
}
</script>

<template>
  <UModal
    v-model:open="open"
    :title="t('accounts.add.title')"
    :description="t('accounts.add.description')"
    :ui="{ content: 'sm:max-w-lg' }"
  >
    <template #body>
      <form
        id="add-account"
        class="flex flex-col gap-4"
        @submit.prevent="submit"
      >
        <UFormField :label="t('accounts.add.address')">
          <UInput
            v-model="email"
            type="email"
            autocomplete="email"
            :placeholder="t('accounts.add.addressPlaceholder')"
            :disabled="busy !== null"
            autofocus
            class="w-full"
          />
        </UFormField>
        <UFormField
          :label="t('accounts.add.password')"
          :help="t('accounts.add.passwordHelp')"
        >
          <UInput
            v-model="password"
            type="password"
            autocomplete="current-password"
            class="w-full"
          />
        </UFormField>
        <UFormField
          :label="t('accounts.add.yourName')"
          :hint="t('accounts.add.optional')"
          :help="t('accounts.add.yourNameHelp')"
        >
          <UInput
            v-model="displayName"
            autocomplete="name"
            class="w-full"
          />
        </UFormField>

        <UAlert
          v-if="oauthOnly"
          color="warning"
          variant="subtle"
          icon="i-lucide-lock"
          :title="t('accounts.add.oauthTitle', { provider: oauthOnly })"
          :description="t('accounts.add.oauthDescription')"
        />
        <UAlert
          v-else-if="error"
          color="error"
          variant="subtle"
          icon="i-lucide-circle-alert"
          :description="error"
        />

        <div
          v-if="config"
          class="rounded-lg border border-default p-3 text-sm"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="min-w-0">
              <p class="font-medium">
                {{ t('accounts.add.servers') }}
                <span
                  v-if="source"
                  class="font-normal text-muted"
                >· {{ t(`accounts.add.source.${source}`) }}</span>
              </p>
              <p
                v-if="!editServers"
                class="truncate text-muted"
              >
                {{ t('accounts.add.incoming', { server: describe(config.imap) }) }}
              </p>
            </div>
            <UButton
              v-if="!editServers"
              :label="t('common.edit')"
              size="xs"
              color="neutral"
              variant="ghost"
              @click="editServers = true"
            />
          </div>

          <div
            v-if="editServers"
            class="mt-3 flex flex-col gap-3"
          >
            <p class="text-xs font-semibold uppercase text-muted">
              {{ t('accounts.add.incomingImap') }}
            </p>
            <div class="grid grid-cols-[1fr_6rem] gap-2">
              <UFormField :label="t('accounts.add.server')">
                <UInput
                  v-model="config.imap.host"
                  class="w-full"
                />
              </UFormField>
              <UFormField :label="t('accounts.add.port')">
                <UInput
                  v-model.number="config.imap.port"
                  type="number"
                  class="w-full"
                />
              </UFormField>
            </div>
            <div class="grid grid-cols-2 gap-2">
              <UFormField :label="t('accounts.add.encryption')">
                <USelect
                  v-model="config.imap.security"
                  :items="securityItems"
                  class="w-full"
                />
              </UFormField>
              <UFormField :label="t('accounts.add.username')">
                <UInput
                  v-model="config.imap.username"
                  class="w-full"
                />
              </UFormField>
            </div>

            <template v-if="config.smtp">
              <p class="mt-1 text-xs font-semibold uppercase text-muted">
                {{ t('accounts.add.outgoingSmtp') }}
              </p>
              <div class="grid grid-cols-[1fr_6rem_8rem] gap-2">
                <UFormField :label="t('accounts.add.server')">
                  <UInput
                    v-model="config.smtp.host"
                    class="w-full"
                  />
                </UFormField>
                <UFormField :label="t('accounts.add.port')">
                  <UInput
                    v-model.number="config.smtp.port"
                    type="number"
                    class="w-full"
                  />
                </UFormField>
                <UFormField :label="t('accounts.add.encryption')">
                  <USelect
                    v-model="config.smtp.security"
                    :items="securityItems"
                    class="w-full"
                  />
                </UFormField>
              </div>
            </template>
          </div>
        </div>
      </form>
    </template>

    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton
          :label="t('common.cancel')"
          color="neutral"
          variant="ghost"
          @click="open = false"
        />
        <UButton
          type="submit"
          form="add-account"
          :label="busy === 'searching' ? t('accounts.add.searching') : busy === 'connecting' ? t('accounts.add.connecting') : t('common.add')"
          :loading="busy !== null"
          :disabled="!canSubmit"
        />
      </div>
    </template>
  </UModal>
</template>
