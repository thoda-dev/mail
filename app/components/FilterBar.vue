<script setup lang="ts">
import type { ListMode } from '~/bindings'

const mail = useMailStore()

const accountsLabel = computed(() => {
  const selected = mail.selectedAccounts
  if (!mail.prefs.accounts || selected.length === mail.accounts.length) return 'Tous'
  const [first, ...rest] = selected
  if (!first) return 'Aucun'
  return rest.length ? `${first.label} + ${rest.length}` : first.label
})

const unreadOnly = computed({
  get: () => mail.prefs.unreadOnly,
  set: (value: boolean) => { mail.setUnreadOnly(value) },
})

const mode = computed({
  get: () => mail.prefs.mode,
  set: (value: ListMode) => { mail.setMode(value) },
})

const unreadOptions = computed(() => [
  { value: false, label: 'Tous' },
  { value: true, label: `Non lus · ${mail.unreadCount}` },
])

const modeOptions: { value: ListMode, label: string }[] = [
  { value: 'threads', label: 'Fils' },
  { value: 'lines', label: 'Lignes' },
]
</script>

<template>
  <div class="flex flex-wrap items-center gap-x-5 gap-y-3 border-b border-default bg-default px-5 py-2.5">
    <UTooltip text="Le filtre des comptes et les groupes arrivent au jalon 5">
      <button
        type="button"
        disabled
        class="flex h-8 items-center gap-2 rounded-lg border border-default bg-default px-2.5 text-[13px] disabled:cursor-default"
      >
        <span class="flex">
          <span
            v-for="account in mail.selectedAccounts.slice(0, 4)"
            :key="account.id"
            class="-mr-[3px] size-2.5 rounded-full border-2 border-(--ui-bg)"
            :style="{ background: account.color }"
          />
        </span>
        <span class="text-toned">Comptes :</span>
        <span class="font-semibold">{{ accountsLabel }}</span>
        <UIcon
          name="i-lucide-chevron-down"
          class="size-3.5"
        />
      </button>
    </UTooltip>

    <SegmentedControl
      v-model="unreadOnly"
      label="Filtre de lecture"
      :options="unreadOptions"
    />

    <SegmentedControl
      v-model="mode"
      class="ml-auto"
      label="Présentation de la liste"
      :options="modeOptions"
    />
  </div>
</template>
