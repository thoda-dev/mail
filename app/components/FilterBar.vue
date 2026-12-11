<script setup lang="ts">
import type { ListFilter, ListMode } from '~/bindings'

const mail = useMailStore()

const filter = computed({
  get: () => mail.prefs.filter,
  set: (value: ListFilter) => { mail.setFilter(value) },
})

const mode = computed({
  get: () => mail.prefs.mode,
  set: (value: ListMode) => { mail.setMode(value) },
})

const filterOptions = computed<{ value: ListFilter, label: string }[]>(() => [
  { value: 'all', label: 'Tous' },
  { value: 'unread', label: `Non lus · ${mail.unreadCount}` },
  { value: 'sent', label: 'Envoyés' },
  { value: 'archived', label: 'Archivés' },
])

const modeOptions: { value: ListMode, label: string }[] = [
  { value: 'threads', label: 'Fils' },
  { value: 'lines', label: 'Lignes' },
]
</script>

<template>
  <div class="flex flex-wrap items-center gap-x-5 gap-y-3 border-b border-default bg-default px-5 py-2.5">
    <AccountFilter />

    <SegmentedControl
      v-model="filter"
      label="Filtre des messages"
      :options="filterOptions"
    />

    <SegmentedControl
      v-model="mode"
      class="ml-auto"
      label="Présentation de la liste"
      :options="modeOptions"
    />
  </div>
</template>
