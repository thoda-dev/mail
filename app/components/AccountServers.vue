<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { commands } from '~/bindings'
import type { Account_Serialize, ImapAccountConfig_Deserialize, Source } from '~/bindings'

/** Serveurs d'un compte IMAP et son mot de passe : vérifiés auprès des deux serveurs avant d'être enregistrés. */
const props = defineProps<{ account: Account_Serialize }>()

const { t } = useI18n()
const toast = useToast()
const config = ref<ImapAccountConfig_Deserialize | null>(null)
const password = ref('')
const loadError = ref<string | null>(null)
const error = ref<string | null>(null)
const saving = ref(false)
const discovering = ref(false)
/** Origine des réglages qui viennent d'être retrouvés, pas encore enregistrés. */
const discovered = ref<Source | null>(null)
const providers = useOauthProviders()
/** Boîte enregistrée : un autre hôte, port ou identifiant peut en désigner une autre, dont la copie locale repart de zéro. */
const saved = ref<{ host: string, port: number, username: string } | null>(null)

/** Connexion dans le navigateur : celle du compte, ou celle qui pourrait remplacer son mot de passe. */
const oauthProvider = computed(() => {
  if (config.value?.oauth) return config.value.oauth
  const provider = saved.value && oauthProviderOf(saved.value.host)
  return provider && providers.value.includes(provider) ? provider : null
})

const otherMailbox = computed(() => {
  const imap = config.value?.imap
  return !!imap && !!saved.value && !sameMailbox(saved.value, imap)
})

async function load() {
  config.value = null
  loadError.value = null
  error.value = null
  discovered.value = null
  password.value = ''
  const id = props.account.id
  try {
    const found = await commands.accountServers(id)
    if (id === props.account.id) {
      remember(found)
      config.value = withSmtp(found)
    }
  }
  catch (e) {
    if (id === props.account.id) loadError.value = String(e)
  }
}

watch(() => props.account.id, load, { immediate: true })

function remember(stored: ImapAccountConfig_Deserialize) {
  saved.value = { host: stored.imap.host, port: stored.imap.port, username: stored.imap.username }
}

/** Un compte sans serveur d'envoi trouvé à l'ajout : on part de celui de réception. */
function withSmtp(found: ImapAccountConfig_Deserialize): ImapAccountConfig_Deserialize {
  return { ...found, smtp: found.smtp ?? { ...found.imap, port: 465, security: 'tls', certificate: null } }
}

/** Relance la recherche des réglages, comme à l'ajout du compte. Rien n'est enregistré avant « Vérifier et enregistrer ». */
async function rediscover() {
  if (discovering.value || saving.value) return
  discovering.value = true
  error.value = null
  discovered.value = null
  const id = props.account.id
  try {
    const found = await commands.discoverAccount(props.account.email)
    if (id !== props.account.id) return
    if (found.kind === 'found') {
      config.value = withSmtp(found.config)
      discovered.value = found.source
    }
    else {
      error.value = found.kind === 'oauthOnly'
        ? t('accounts.add.oauthTitle', { provider: found.providerName })
        : t('accounts.manage.notFound')
    }
  }
  finally {
    discovering.value = false
  }
}

async function save() {
  if (!config.value || saving.value) return
  saving.value = true
  error.value = null
  const id = props.account.id
  try {
    const result = await commands.updateAccountServers(id, config.value, password.value || null)
    if (id !== props.account.id) return
    // Avec le certificat local retenu, s'il y en a un.
    remember(result)
    config.value = withSmtp(result)
    discovered.value = null
    password.value = ''
    toast.add({ title: t('accounts.manage.serversSaved'), description: props.account.email, icon: 'i-lucide-check' })
  }
  catch (e) {
    if (id === props.account.id) error.value = String(e)
  }
  finally {
    saving.value = false
  }
}
</script>

<template>
  <div class="flex flex-col gap-4">
    <div
      v-if="loadError"
      class="flex items-center gap-2 text-sm text-error"
    >
      <span class="flex-1">{{ loadError }}</span>
      <UButton
        :label="t('common.retry')"
        color="neutral"
        variant="outline"
        size="xs"
        @click="load"
      />
    </div>
    <AccountOauth
      v-else-if="config && oauthProvider"
      :key="account.id"
      :account="account"
      :provider="oauthProvider"
      :config="config"
      @connected="load"
    />
    <form
      v-if="!loadError && config && !config.oauth"
      class="flex flex-col gap-4"
      @submit.prevent="save"
    >
      <ServerFields
        v-model:server="config.imap"
        :title="t('accounts.add.incomingImap')"
        :disabled="saving || discovering"
      />
      <ServerFields
        v-if="config.smtp"
        v-model:server="config.smtp"
        :title="t('accounts.add.outgoingSmtp')"
        :disabled="saving || discovering"
      />
      <UFormField
        :label="t('accounts.add.password')"
        :help="t('accounts.manage.passwordHelp')"
      >
        <UInput
          v-model="password"
          type="password"
          autocomplete="current-password"
          :placeholder="t('accounts.manage.passwordUnchanged')"
          :disabled="saving"
          class="w-full"
        />
      </UFormField>
      <UAlert
        v-if="discovered"
        color="primary"
        variant="subtle"
        icon="i-lucide-wand-sparkles"
        :description="t('accounts.manage.discovered', { source: t(`accounts.add.source.${discovered}`) })"
      />
      <UAlert
        v-if="otherMailbox"
        color="warning"
        variant="subtle"
        icon="i-lucide-refresh-cw"
        :description="t('accounts.manage.otherMailbox')"
      />
      <UAlert
        v-if="error"
        color="error"
        variant="subtle"
        icon="i-lucide-circle-alert"
        :description="error"
      />
      <div class="flex justify-between gap-2">
        <UButton
          :label="discovering ? t('accounts.manage.discovering') : t('accounts.manage.rediscover')"
          icon="i-lucide-wand-sparkles"
          color="neutral"
          variant="outline"
          :loading="discovering"
          :disabled="saving"
          @click="rediscover"
        />
        <UButton
          type="submit"
          :label="saving ? t('accounts.manage.checking') : t('accounts.manage.checkAndSave')"
          :loading="saving"
          :disabled="discovering"
        />
      </div>
    </form>
  </div>
</template>
