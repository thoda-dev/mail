<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { ServerConfig } from '~/bindings'

const open = defineModel<boolean>('open', { default: false })
const { t } = useI18n()
const toast = useToast()

const { email, password, displayName, busy, error, oauthOnly, signingIn, config, source, editServers, canSubmit, submit, signIn, cancelSignIn } = useAddAccount(
  open,
  address => toast.add({ title: t('accounts.add.added'), description: t('accounts.add.syncing', { address }), icon: 'i-lucide-check' }),
)

const providers = useOauthProviders()
/** Page à proposer quand le fournisseur refuse les mots de passe. */
const requiredProvider = computed(() => providers.value.find(p => p === oauthOnly.value?.provider))

function describe(server: ServerConfig) {
  return describeServer(server, t('accounts.add.securityNone'))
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
        <template v-if="providers.length">
          <OauthWaiting
            v-if="signingIn"
            :provider="signingIn"
            @cancel="cancelSignIn"
          />
          <div
            v-else
            class="flex gap-2"
          >
            <OauthButton
              v-for="provider in providers"
              :key="provider"
              :provider="provider"
              :disabled="busy !== null"
              class="flex-1"
              @click="signIn(provider)"
            />
          </div>
          <USeparator :label="t('accounts.oauth.or')" />
        </template>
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
            :disabled="busy === 'browser'"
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
          :title="t('accounts.add.oauthTitle', { provider: oauthOnly.name })"
          :description="requiredProvider ? t('accounts.oauth.required', { provider: oauthName(requiredProvider) }) : t('accounts.add.oauthDescription')"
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
              <template v-if="!editServers">
                <p class="truncate text-muted">
                  {{ t('accounts.add.incoming', { server: describe(config.imap) }) }}
                </p>
                <p
                  v-if="config.smtp"
                  class="truncate text-muted"
                >
                  {{ t('accounts.add.outgoing', { server: describe(config.smtp) }) }}
                </p>
              </template>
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
            class="mt-3 flex flex-col gap-4"
          >
            <ServerFields
              v-model:server="config.imap"
              :title="t('accounts.add.incomingImap')"
            />
            <ServerFields
              v-if="config.smtp"
              v-model:server="config.smtp"
              :title="t('accounts.add.outgoingSmtp')"
            />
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
          :loading="busy === 'searching' || busy === 'connecting'"
          :disabled="!canSubmit"
        />
      </div>
    </template>
  </UModal>
</template>
