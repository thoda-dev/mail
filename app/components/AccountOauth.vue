<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { commands } from '~/bindings'
import type { Account_Serialize, ImapAccountConfig_Deserialize, OauthProvider } from '~/bindings'

/** Connexion d'un compte par la page de Google ou de Microsoft : la refaire, ou la prendre à la place d'un mot de passe. */
const props = defineProps<{ account: Account_Serialize, provider: OauthProvider, config: ImapAccountConfig_Deserialize }>()
const emit = defineEmits<{ connected: [] }>()

const { t } = useI18n()
const toast = useToast()
const waiting = ref(false)
const error = ref<string | null>(null)
const connected = computed(() => !!props.config.oauth)
const name = computed(() => oauthName(props.provider))

let attempt = 0

async function connect() {
  if (waiting.value) return
  const started = ++attempt
  waiting.value = true
  error.value = null
  const email = props.account.email
  try {
    await commands.reconnectOauthAccount(props.account.id)
    toast.add({ title: t('accounts.oauth.reconnected'), description: email, icon: 'i-lucide-check' })
    if (started === attempt) emit('connected')
  }
  catch (e) {
    if (started === attempt) error.value = String(e)
  }
  finally {
    if (started === attempt) waiting.value = false
  }
}

function cancel() {
  if (!waiting.value) return
  attempt++
  waiting.value = false
  void commands.cancelOauthSignIn()
}

onBeforeUnmount(cancel)
</script>

<template>
  <div class="flex flex-col gap-3">
    <OauthWaiting
      v-if="waiting"
      :provider="provider"
      @cancel="cancel"
    />
    <div
      v-else
      class="flex items-center justify-between gap-3 rounded-lg border border-default p-3 text-sm"
    >
      <div class="min-w-0">
        <p class="font-medium">
          {{ connected ? t('accounts.oauth.connected', { provider: name }) : t('accounts.oauth.available', { provider: name }) }}
        </p>
        <template v-if="connected">
          <p class="truncate text-muted">
            {{ t('accounts.add.incoming', { server: describeServer(config.imap, t('accounts.add.securityNone')) }) }}
          </p>
          <p
            v-if="config.smtp"
            class="truncate text-muted"
          >
            {{ t('accounts.add.outgoing', { server: describeServer(config.smtp, t('accounts.add.securityNone')) }) }}
          </p>
        </template>
        <p
          v-else
          class="text-muted"
        >
          {{ t('accounts.oauth.availableHelp') }}
        </p>
      </div>
      <OauthButton
        :provider="provider"
        :label="connected ? t('accounts.oauth.reconnect') : undefined"
        class="shrink-0"
        @click="connect"
      />
    </div>
    <UAlert
      v-if="error"
      color="error"
      variant="subtle"
      icon="i-lucide-circle-alert"
      :description="error"
    />
  </div>
</template>
