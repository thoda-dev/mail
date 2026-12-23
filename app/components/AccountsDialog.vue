<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { TabsItem } from '@nuxt/ui'
import type { Account_Serialize } from '~/bindings'

/** Tout ce qui concerne un compte : serveurs et mot de passe, adresses d'envoi, signature, retrait. */
const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ addAccount: [], removeAccount: [account: Account_Serialize] }>()

const { t } = useI18n()
const mail = useMailStore()
const selectedId = ref<number>()
const tab = ref<'servers' | 'addresses' | 'signature'>('servers')

const selected = computed(() => mail.accounts.find(a => a.id === selectedId.value))

// À l'ouverture, et quand le compte affiché disparaît : le premier compte coché dans le filtre, sinon le premier.
watch([open, () => mail.accounts], () => {
  if (open.value && !selected.value) selectedId.value = mail.selectedAccounts[0]?.id ?? mail.accounts[0]?.id
}, { immediate: true })

const tabs = computed<TabsItem[]>(() => [
  ...(selected.value?.kind === 'imap' ? [{ label: t('accounts.manage.servers'), value: 'servers', icon: 'i-lucide-server' }] : []),
  { label: t('accounts.manage.addresses'), value: 'addresses', icon: 'i-lucide-at-sign' },
  { label: t('accounts.manage.signature'), value: 'signature', icon: 'i-lucide-signature' },
])

// Un compte de démonstration n'a pas de serveurs.
watch(tabs, (items) => {
  if (selected.value && !items.some(i => i.value === tab.value)) tab.value = items[0]!.value as typeof tab.value
}, { immediate: true })
</script>

<template>
  <UModal
    v-model:open="open"
    :title="t('accounts.manage.title')"
    :description="t('accounts.manage.description')"
    :ui="{ content: 'sm:max-w-3xl' }"
  >
    <template #body>
      <div class="grid min-h-[26rem] grid-cols-[13rem_1fr] gap-5">
        <nav class="flex flex-col gap-1 border-r border-default pr-3">
          <button
            v-for="account in mail.accounts"
            :key="account.id"
            type="button"
            class="flex flex-col items-start rounded-md px-2.5 py-1.5 text-left text-sm hover:bg-elevated"
            :class="account.id === selectedId ? 'bg-elevated' : ''"
            :aria-current="account.id === selectedId ? 'true' : undefined"
            @click="selectedId = account.id"
          >
            <span class="flex w-full items-center gap-2 font-medium">
              <span
                class="size-2 shrink-0 rounded-full"
                :style="{ background: account.color }"
              />
              <span class="truncate">{{ account.label }}</span>
            </span>
            <span class="w-full truncate pl-4 text-xs text-muted">{{ account.email }}</span>
          </button>
          <UButton
            :label="t('app.palette.addAccount')"
            icon="i-lucide-user-plus"
            color="neutral"
            variant="ghost"
            size="sm"
            class="mt-1"
            @click="emit('addAccount')"
          />
        </nav>

        <div
          v-if="selected"
          class="flex min-w-0 flex-col gap-4"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="min-w-0">
              <p class="truncate font-semibold">
                {{ selected.label }}
              </p>
              <p class="selectable truncate text-sm text-muted">
                {{ selected.email }}
              </p>
            </div>
            <UButton
              v-if="selected.kind !== 'demo'"
              :label="t('accounts.manage.remove')"
              icon="i-lucide-user-minus"
              color="error"
              variant="ghost"
              size="sm"
              @click="emit('removeAccount', selected)"
            />
          </div>
          <UTabs
            v-model="tab"
            :items="tabs"
            :content="false"
            variant="link"
            size="sm"
          />
          <AccountServers
            v-if="tab === 'servers' && selected.kind === 'imap'"
            :account="selected"
          />
          <AccountSendingAddresses
            v-else-if="tab === 'addresses'"
            :account="selected"
          />
          <AccountSignature
            v-else-if="tab === 'signature'"
            :account-id="selected.id"
          />
        </div>
        <p
          v-else
          class="m-auto text-sm text-muted"
        >
          {{ t('accounts.sending.addAccountFirst') }}
        </p>
      </div>
    </template>
  </UModal>
</template>
