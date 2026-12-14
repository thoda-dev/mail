<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { Account_Serialize } from '~/bindings'

const { t } = useI18n()
const mail = useMailStore()
const query = ref('')

const allIds = computed(() => mail.accounts.map(a => a.id))
const selection = computed(() => mail.prefs.accounts)

const label = computed(() => {
  const selected = mail.selectedAccounts
  if (!selection.value || selected.length === mail.accounts.length) return t('app.accountFilter.all')
  const [first, ...rest] = selected
  if (!first) return t('app.accountFilter.none')
  return rest.length ? `${first.label} + ${rest.length}` : first.label
})

function matches(account: Account_Serialize) {
  const q = query.value.trim().toLowerCase()
  return !q || account.label.toLowerCase().includes(q) || account.email.toLowerCase().includes(q)
}

const sections = computed(() => {
  const groups = mail.groups.map(group => ({
    id: group.id,
    label: group.label,
    accounts: mail.accounts.filter(a => a.groupId === group.id),
  }))
  const ungrouped = mail.accounts.filter(a => a.groupId === null || !mail.groups.some(g => g.id === a.groupId))
  return [...groups, { id: null, label: groups.length ? t('app.accountFilter.ungrouped') : null, accounts: ungrouped }]
    .map(section => ({ ...section, visible: section.accounts.filter(matches) }))
    .filter(section => section.visible.length)
})

function groupState(accounts: Account_Serialize[]) {
  const checked = accounts.filter(a => isSelected(selection.value, a.id)).length
  if (checked === 0) return false
  return checked === accounts.length ? true : 'indeterminate'
}

function toggle(id: number) {
  mail.setAccounts(toggleAccount(selection.value, allIds.value, id))
}

function toggleWholeGroup(accounts: Account_Serialize[]) {
  mail.setAccounts(toggleGroup(selection.value, allIds.value, accounts.map(a => a.id)))
}

function only(ids: number[]) {
  mail.setAccounts(onlyAccounts(allIds.value, ids))
}
</script>

<template>
  <UPopover :content="{ align: 'start', sideOffset: 6 }">
    <button
      type="button"
      class="flex h-8 items-center gap-2 rounded-lg border border-default bg-default px-2.5 text-[13px] hover:bg-elevated disabled:cursor-default disabled:opacity-60"
      :disabled="!mail.hasAccounts"
    >
      <span class="flex">
        <span
          v-for="account in mail.selectedAccounts.slice(0, 4)"
          :key="account.id"
          class="-mr-[3px] size-2.5 rounded-full border-2 border-(--ui-bg)"
          :style="{ background: account.color }"
        />
      </span>
      <span class="text-toned">{{ t('app.accountFilter.accounts') }}</span>
      <span class="font-semibold">{{ label }}</span>
      <UIcon
        name="i-lucide-chevron-down"
        class="size-3.5"
      />
    </button>

    <template #content>
      <div class="flex w-80 flex-col gap-1 p-2 text-sm">
        <UInput
          v-if="mail.accounts.length > 5"
          v-model="query"
          icon="i-lucide-search"
          :placeholder="t('app.accountFilter.filterPlaceholder')"
          size="sm"
          class="mb-1"
        />
        <button
          type="button"
          class="rounded-md px-2 py-1.5 text-left font-medium hover:bg-elevated"
          @click="mail.setAccounts(null)"
        >
          {{ t('app.accountFilter.allAccounts') }}
        </button>

        <div
          v-for="section in sections"
          :key="section.id ?? 'none'"
          class="flex flex-col"
        >
          <div
            v-if="section.label"
            class="mt-1 flex items-center justify-between gap-2 rounded-md px-2 py-1.5 hover:bg-elevated"
          >
            <UCheckbox
              :model-value="groupState(section.accounts)"
              :label="section.label"
              :ui="{ label: 'font-semibold' }"
              @update:model-value="toggleWholeGroup(section.accounts)"
            />
            <span class="text-xs text-muted">{{ section.accounts.filter(a => isSelected(selection, a.id)).length }}/{{ section.accounts.length }}</span>
          </div>

          <div
            v-for="account in section.visible"
            :key="account.id"
            class="group flex items-center gap-2 rounded-md px-2 py-1.5 hover:bg-elevated"
            :class="section.label ? 'pl-6' : ''"
          >
            <UCheckbox
              :model-value="isSelected(selection, account.id)"
              class="min-w-0 flex-1"
              @update:model-value="toggle(account.id)"
            >
              <template #label>
                <span class="flex min-w-0 items-center gap-2">
                  <span
                    class="size-2 shrink-0 rounded-full"
                    :style="{ background: account.color }"
                  />
                  <span class="truncate">{{ account.label }}</span>
                  <span class="truncate text-xs text-muted">{{ account.email }}</span>
                </span>
              </template>
            </UCheckbox>
            <span
              v-if="mail.unreadByAccount[account.id]"
              class="text-xs font-semibold text-primary"
            >{{ mail.unreadByAccount[account.id] }}</span>
            <button
              type="button"
              class="text-xs text-muted opacity-0 group-hover:opacity-100 hover:text-default focus:opacity-100"
              @click="only([account.id])"
            >
              {{ t('app.accountFilter.only') }}
            </button>
          </div>
        </div>
      </div>
    </template>
  </UPopover>
</template>
