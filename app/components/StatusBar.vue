<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { Account_Serialize } from '~/bindings'
import { intlLocale } from '~/i18n'

const { t } = useI18n()
const mail = useMailStore()
const updates = useUpdates()

/** Créé à l'usage : la langue peut changer en cours de route. */
function formatTime(at: number) {
  return new Intl.DateTimeFormat(intlLocale(), { hour: '2-digit', minute: '2-digit' }).format(at)
}

function state(account: Account_Serialize) {
  if (mail.syncing.has(account.id)) return { icon: 'i-lucide-loader-circle', class: 'animate-spin text-muted', tip: t('app.statusBar.syncing') }
  const error = mail.syncErrors[account.id]
  if (error) return { icon: 'i-lucide-circle-alert', class: 'text-warning', tip: error }
  const at = mail.lastSynced[account.id]
  return { icon: 'i-lucide-check', class: 'text-muted', tip: at ? t('app.statusBar.upToDate', { time: formatTime(at) }) : t('app.statusBar.waiting') }
}

const allSyncing = computed(() => mail.accounts.every(a => mail.syncing.has(a.id)))

const summary = computed(() => {
  const busy = mail.accounts.filter(a => mail.syncing.has(a.id)).length
  if (busy) return t('app.statusBar.syncingAccounts', { n: busy }, busy)
  const failed = mail.accounts.filter(a => mail.syncErrors[a.id]).length
  if (failed) return t('app.statusBar.failedAccounts', { n: failed }, failed)
  const times = mail.accounts.map(a => mail.lastSynced[a.id]).filter((t): t is number => t !== undefined)
  // L'heure du compte synchronisé le moins récemment : tout est à jour depuis.
  return times.length === mail.accounts.length && times.length ? t('app.statusBar.upToDate', { time: formatTime(Math.min(...times)) }) : ''
})
</script>

<template>
  <footer
    v-if="mail.hasAccounts"
    class="flex h-6 shrink-0 items-center gap-3 border-t border-default px-3 text-[11px] text-muted"
  >
    <UTooltip
      v-for="account in mail.accounts"
      :key="account.id"
      :text="[account.email, state(account).tip, mail.syncing.has(account.id) ? null : t('app.statusBar.clickToSync')].filter(Boolean).join(' · ')"
    >
      <button
        type="button"
        class="flex min-w-0 items-center gap-1.5 hover:text-default disabled:cursor-default disabled:hover:text-muted"
        :disabled="mail.syncing.has(account.id)"
        @click="mail.syncNow([account.id])"
      >
        <span
          class="size-1.5 shrink-0 rounded-full"
          :style="{ background: account.color }"
        />
        <span class="truncate">{{ account.label }}</span>
        <UIcon
          :name="state(account).icon"
          class="size-3 shrink-0"
          :class="state(account).class"
        />
      </button>
    </UTooltip>
    <span class="ml-auto shrink-0">{{ summary }}</span>
    <!-- Reste proposé tant que la mise à jour attend, même une fois la notification fermée. -->
    <button
      v-if="updates.ready.value"
      type="button"
      class="flex shrink-0 items-center gap-1 font-medium text-primary hover:underline"
      @click="updates.restart()"
    >
      <UIcon
        name="i-lucide-circle-arrow-up"
        class="size-3"
      />
      {{ t('app.statusBar.restartToUpdate', { version: updates.ready.value }) }}
    </button>
    <UTooltip :text="t('app.statusBar.syncAll')">
      <button
        type="button"
        class="flex shrink-0 items-center hover:text-default disabled:cursor-default disabled:opacity-50 disabled:hover:text-muted"
        :aria-label="t('app.statusBar.syncAll')"
        :disabled="allSyncing"
        @click="mail.syncNow()"
      >
        <UIcon
          name="i-lucide-refresh-cw"
          class="size-3"
        />
      </button>
    </UTooltip>
  </footer>
</template>
