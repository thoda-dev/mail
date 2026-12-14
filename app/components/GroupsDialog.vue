<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { commands } from '~/bindings'
import type { AccountGroup_Serialize, Account_Serialize } from '~/bindings'

/** Groupes de comptes : les créer, les nommer, leur donner une touche, y ranger les comptes. La liste se relit à l'événement `accountsChanged`. */
const open = defineModel<boolean>('open', { default: false })

const { t } = useI18n()
const mail = useMailStore()
const toast = useToast()
const newLabel = ref('')
/** Noms en cours de saisie, enregistrés en quittant le champ. */
const labels = ref<Record<number, string>>({})

watch(() => mail.groups, (groups) => {
  labels.value = Object.fromEntries(groups.map(g => [g.id, g.label]))
}, { immediate: true })

/** 0 tient lieu de « aucun » : un menu ne propose pas de valeur nulle. */
const hotkeyItems = computed(() => [{ label: t('accounts.groups.hotkeyNone'), value: 0 }, ...Array.from({ length: 9 }, (_, i) => ({ label: t('accounts.groups.hotkeyKey', { n: i + 1 }), value: i + 1 }))])
const groupItems = computed(() => [{ label: t('accounts.groups.noGroup'), value: 0 }, ...mail.groups.map(g => ({ label: g.label, value: g.id }))])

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

async function add() {
  if (!newLabel.value.trim()) return
  if (await act(() => commands.createGroup(newLabel.value), t('accounts.groups.createFailed'))) newLabel.value = ''
}

async function rename(group: AccountGroup_Serialize) {
  const label = labels.value[group.id] ?? ''
  if (label.trim() === group.label) return
  if (!await act(() => commands.updateGroup(group.id, label, group.hotkey), t('accounts.groups.renameFailed'))) {
    labels.value[group.id] = group.label
  }
}

function setHotkey(group: AccountGroup_Serialize, key: number) {
  return act(() => commands.updateGroup(group.id, group.label, key || null), t('accounts.groups.hotkeyFailed'))
}

function move(index: number, delta: -1 | 1) {
  return act(() => commands.reorderGroups(moveItem(mail.groups.map(g => g.id), index, delta)), t('accounts.groups.reorderFailed'))
}

function remove(group: AccountGroup_Serialize) {
  return act(() => commands.deleteGroup(group.id), t('accounts.groups.deleteFailed'))
}

function assign(account: Account_Serialize, group: number) {
  return act(() => commands.setAccountGroup(account.id, group || null), t('accounts.groups.assignFailed'))
}
</script>

<template>
  <UModal
    v-model:open="open"
    :title="t('accounts.groups.title')"
    :description="t('accounts.groups.description')"
    :ui="{ content: 'sm:max-w-xl' }"
  >
    <template #body>
      <div class="flex flex-col gap-6">
        <section class="flex flex-col gap-2">
          <h3 class="text-xs font-semibold tracking-wide text-muted uppercase">
            {{ t('accounts.groups.groups') }}
          </h3>
          <p
            v-if="mail.groups.length === 0"
            class="text-sm text-muted"
          >
            {{ t('accounts.groups.empty') }}
          </p>
          <ul
            v-else
            class="flex flex-col gap-1.5"
          >
            <li
              v-for="(group, index) in mail.groups"
              :key="group.id"
              class="flex items-center gap-2"
            >
              <UInput
                v-model="labels[group.id]"
                :aria-label="t('accounts.groups.nameOf', { label: group.label })"
                size="sm"
                class="min-w-0 flex-1"
                @blur="rename(group)"
                @keydown.enter="rename(group)"
              />
              <USelect
                :model-value="group.hotkey ?? 0"
                :items="hotkeyItems"
                :aria-label="t('accounts.groups.hotkeyOf', { label: group.label })"
                size="sm"
                class="w-32"
                @update:model-value="setHotkey(group, Number($event))"
              />
              <UButton
                icon="i-lucide-arrow-up"
                color="neutral"
                variant="ghost"
                size="sm"
                :disabled="index === 0"
                :aria-label="t('accounts.groups.moveUp', { label: group.label })"
                @click="move(index, -1)"
              />
              <UButton
                icon="i-lucide-arrow-down"
                color="neutral"
                variant="ghost"
                size="sm"
                :disabled="index === mail.groups.length - 1"
                :aria-label="t('accounts.groups.moveDown', { label: group.label })"
                @click="move(index, 1)"
              />
              <UButton
                icon="i-lucide-trash-2"
                color="neutral"
                variant="ghost"
                size="sm"
                :aria-label="t('accounts.groups.delete', { label: group.label })"
                :title="t('accounts.groups.deleteTitle')"
                @click="remove(group)"
              />
            </li>
          </ul>
          <form
            class="flex items-center gap-2"
            @submit.prevent="add"
          >
            <UInput
              v-model="newLabel"
              :placeholder="t('accounts.groups.newGroup')"
              :aria-label="t('accounts.groups.newGroupName')"
              size="sm"
              class="min-w-0 flex-1"
            />
            <UButton
              type="submit"
              :label="t('common.add')"
              icon="i-lucide-plus"
              color="neutral"
              variant="outline"
              size="sm"
              :disabled="!newLabel.trim()"
            />
          </form>
        </section>

        <section
          v-if="mail.groups.length"
          class="flex flex-col gap-2"
        >
          <h3 class="text-xs font-semibold tracking-wide text-muted uppercase">
            {{ t('accounts.groups.accounts') }}
          </h3>
          <ul class="flex flex-col gap-1.5">
            <li
              v-for="account in mail.accounts"
              :key="account.id"
              class="flex items-center gap-2 text-sm"
            >
              <span
                class="size-2 shrink-0 rounded-full"
                :style="{ background: account.color }"
              />
              <span class="truncate font-medium">{{ account.label }}</span>
              <span class="min-w-0 flex-1 truncate text-xs text-muted">{{ account.email }}</span>
              <USelect
                :model-value="account.groupId ?? 0"
                :items="groupItems"
                :aria-label="t('accounts.groups.groupOf', { label: account.label })"
                size="sm"
                class="w-40"
                @update:model-value="assign(account, Number($event))"
              />
            </li>
          </ul>
        </section>
      </div>
    </template>
  </UModal>
</template>
