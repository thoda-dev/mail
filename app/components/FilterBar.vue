<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { ListFilter, ListMode } from '~/bindings'

const { t } = useI18n()
const mail = useMailStore()

const filter = computed({
  get: () => mail.prefs.filter,
  set: (value: ListFilter) => { mail.setFilter(value) },
})

const mode = computed({
  get: () => mail.prefs.mode,
  set: (value: ListMode) => { mail.setMode(value) },
})

const unreadFirst = computed({
  get: () => mail.prefs.unreadFirst,
  set: (value: boolean) => { mail.setUnreadFirst(value) },
})

const orderOptions = computed(() => [
  { value: false, label: t('app.filters.byDate') },
  { value: true, label: t('app.filters.unreadFirst') },
])

const filterOptions = computed<{ value: ListFilter, label: string }[]>(() => [
  { value: 'all', label: t('app.filters.all') },
  { value: 'unread', label: t('app.filters.unread', { n: mail.unreadCount }) },
  { value: 'sent', label: t('app.filters.sent') },
  { value: 'archived', label: t('app.filters.archived') },
  { value: 'drafts', label: t('app.filters.drafts') },
])

const modeOptions = computed<{ value: ListMode, label: string }[]>(() => [
  { value: 'threads', label: t('app.filters.threads') },
  { value: 'lines', label: t('app.filters.lines') },
])
</script>

<template>
  <div class="flex flex-wrap items-center gap-x-5 gap-y-3 border-b border-default bg-default px-5 py-2.5">
    <AccountFilter />

    <SegmentedControl
      v-model="filter"
      :label="t('app.filters.filterLabel')"
      :options="filterOptions"
    />

    <SegmentedControl
      v-if="mail.prefs.filter !== 'unread' && mail.prefs.filter !== 'drafts'"
      v-model="unreadFirst"
      :label="t('app.filters.orderLabel')"
      :options="orderOptions"
    />

    <SegmentedControl
      v-model="mode"
      class="ml-auto"
      :label="t('app.filters.modeLabel')"
      :options="modeOptions"
    />
  </div>
</template>
