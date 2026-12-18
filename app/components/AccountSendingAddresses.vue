<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { commands } from '~/bindings'
import type { Account_Serialize, AccountAddress_Serialize, Address_Serialize } from '~/bindings'

/** Adresses d'envoi d'un compte, en plus de sa principale (alias, domaine perso…). La liste se relit à l'événement `accountsChanged`. */
const props = defineProps<{ account: Account_Serialize }>()

const { t } = useI18n()
const mail = useMailStore()
const toast = useToast()
const adding = ref({ email: '', name: '' })
/** Adresses vues dans son dossier Envoyés, pas encore les siennes. */
const suggestions = ref<Address_Serialize[]>([])
/** Noms en cours de saisie, enregistrés en quittant le champ. */
const names = ref<Record<number, string>>({})

const addresses = computed(() => mail.addresses.filter(a => a.accountId === props.account.id))

watch(() => mail.addresses, (list) => {
  names.value = Object.fromEntries(list.map(a => [a.id, a.displayName ?? '']))
}, { immediate: true })

async function loadSuggestions() {
  const id = props.account.id
  const found = await commands.sendingAddressSuggestions(id).catch(() => [])
  if (id === props.account.id) suggestions.value = found
}

watch(() => props.account.id, () => {
  adding.value = { email: '', name: '' }
  suggestions.value = []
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

async function add(email: string, name: string | null) {
  if (!email.trim()) return
  if (await act(() => commands.addAccountAddress(props.account.id, email, name?.trim() || null), t('accounts.sending.addFailed'))) {
    adding.value = { email: '', name: '' }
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
  <div class="flex flex-col gap-2">
    <p class="text-sm text-muted">
      {{ t('accounts.sending.description') }}
    </p>
    <ul
      v-if="addresses.length"
      class="flex flex-col gap-1.5"
    >
      <li
        v-for="address in addresses"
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
      v-for="found in suggestions"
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
        @click="add(found.email, found.name)"
      />
    </div>
    <form
      class="flex items-center gap-2"
      @submit.prevent="add(adding.email, adding.name)"
    >
      <UInput
        v-model="adding.email"
        :placeholder="t('accounts.sending.newAddressPlaceholder')"
        :aria-label="t('accounts.sending.newAddressFor', { label: account.label })"
        size="sm"
        class="min-w-0 flex-1"
      />
      <UInput
        v-model="adding.name"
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
        :disabled="!adding.email.trim()"
      />
    </form>
  </div>
</template>
