<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { commands } from '~/bindings'
import type { AccountAddress_Serialize, Address_Serialize } from '~/bindings'

/** Adresses d'envoi des comptes, en plus de leur principale (alias, domaine perso…). La liste se relit à l'événement `accountsChanged`. */
const open = defineModel<boolean>('open', { default: false })

const { t } = useI18n()
const mail = useMailStore()
const toast = useToast()
/** Saisie d'ajout de chaque compte. */
const adding = ref<Record<number, { email: string, name: string }>>({})
/** Adresses vues dans le dossier Envoyés de chaque compte, pas encore les siennes. */
const suggestions = ref<Record<number, Address_Serialize[]>>({})
/** Noms en cours de saisie, enregistrés en quittant le champ. */
const names = ref<Record<number, string>>({})

const accounts = computed(() => mail.accounts)

watch(() => mail.addresses, (list) => {
  names.value = Object.fromEntries(list.map(a => [a.id, a.displayName ?? '']))
}, { immediate: true })

async function loadSuggestions() {
  const entries = await Promise.all(accounts.value.map(async a => [a.id, await commands.sendingAddressSuggestions(a.id).catch(() => [])] as const))
  suggestions.value = Object.fromEntries(entries)
}

watch(open, (isOpen) => {
  if (!isOpen) return
  adding.value = Object.fromEntries(accounts.value.map(a => [a.id, { email: '', name: '' }]))
  void loadSuggestions()
}, { immediate: true })

async function act(action: () => Promise<unknown>, failure: string) {
  try {
    await action()
    return true
  }
  catch (e) {
    toast.add({ title: failure, description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
    return false
  }
}

async function add(accountId: number, email: string, name: string | null) {
  if (!email.trim()) return
  if (await act(() => commands.addAccountAddress(accountId, email, name?.trim() || null), t('accounts.sending.addFailed'))) {
    adding.value[accountId] = { email: '', name: '' }
    void loadSuggestions()
  }
}

async function rename(address: AccountAddress_Serialize) {
  const name = names.value[address.id]?.trim() ?? ''
  if (name === (address.displayName ?? '')) return
  await act(() => commands.renameAccountAddress(address.id, name || null), t('accounts.sending.renameFailed'))
}

async function remove(address: AccountAddress_Serialize) {
  if (await act(() => commands.removeAccountAddress(address.id), t('accounts.sending.removeFailed'))) void loadSuggestions()
}
</script>

<template>
  <UModal
    v-model:open="open"
    :title="t('accounts.sending.title')"
    :description="t('accounts.sending.description')"
    :ui="{ content: 'sm:max-w-xl' }"
  >
    <template #body>
      <p
        v-if="!accounts.length"
        class="text-sm text-muted"
      >
        {{ t('accounts.sending.addAccountFirst') }}
      </p>
      <div
        v-else
        class="flex flex-col gap-6"
      >
        <section
          v-for="account in accounts"
          :key="account.id"
          class="flex flex-col gap-2"
        >
          <h3 class="flex items-center gap-2 text-sm font-semibold">
            <span
              class="size-2 rounded-full"
              :style="{ background: account.color }"
            />
            {{ account.label }}
            <span class="font-normal text-muted">{{ account.email }}</span>
          </h3>
          <ul
            v-if="mail.addresses.some(a => a.accountId === account.id)"
            class="flex flex-col gap-1.5"
          >
            <li
              v-for="address in mail.addresses.filter(a => a.accountId === account.id)"
              :key="address.id"
              class="flex items-center gap-2"
            >
              <span class="selectable min-w-0 flex-1 truncate text-sm">{{ address.email }}</span>
              <UInput
                v-model="names[address.id]"
                :placeholder="account.displayName ?? t('common.displayName')"
                :aria-label="t('accounts.sending.displayNameFor', { email: address.email })"
                size="sm"
                class="w-44"
                @blur="rename(address)"
                @keydown.enter="rename(address)"
              />
              <UButton
                icon="i-lucide-trash-2"
                color="neutral"
                variant="ghost"
                size="sm"
                :aria-label="t('accounts.sending.removeAddress', { email: address.email })"
                @click="remove(address)"
              />
            </li>
          </ul>
          <div
            v-for="found in suggestions[account.id] ?? []"
            :key="found.email"
            class="flex items-center gap-2 rounded-md bg-elevated px-2.5 py-1.5 text-sm"
          >
            <UIcon
              name="i-lucide-lightbulb"
              class="size-3.5 shrink-0 text-muted"
            />
            <i18n-t
              keypath="accounts.sending.alreadyUsed"
              tag="span"
              class="min-w-0 flex-1 truncate"
            >
              <template #email>
                <strong>{{ found.email }}</strong>
              </template>
            </i18n-t>
            <UButton
              :label="t('common.add')"
              color="neutral"
              variant="outline"
              size="xs"
              @click="add(account.id, found.email, found.name)"
            />
          </div>
          <form
            v-if="adding[account.id]"
            class="flex items-center gap-2"
            @submit.prevent="add(account.id, adding[account.id]!.email, adding[account.id]!.name)"
          >
            <UInput
              v-model="adding[account.id]!.email"
              :placeholder="t('accounts.sending.newAddressPlaceholder')"
              :aria-label="t('accounts.sending.newAddressFor', { label: account.label })"
              size="sm"
              class="min-w-0 flex-1"
            />
            <UInput
              v-model="adding[account.id]!.name"
              :placeholder="account.displayName ?? t('common.displayName')"
              :aria-label="t('common.displayName')"
              size="sm"
              class="w-44"
            />
            <UButton
              type="submit"
              icon="i-lucide-plus"
              color="neutral"
              variant="outline"
              size="sm"
              :aria-label="t('accounts.sending.addTo', { label: account.label })"
              :disabled="!adding[account.id]!.email.trim()"
            />
          </form>
        </section>
      </div>
    </template>
  </UModal>
</template>
