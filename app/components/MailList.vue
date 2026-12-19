<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { intlLocale } from '~/i18n'

defineEmits<{ addAccount: [] }>()

const { t } = useI18n()
const mail = useMailStore()
const reader = useReaderStore()
const loadingDemo = ref(false)
const number = (n: number) => new Intl.NumberFormat(intlLocale()).format(n)
/** Un seul fil déplié à la fois. */
const expanded = ref<number | null>(null)

const failures = computed(() =>
  Object.entries(mail.syncErrors).flatMap(([id, message]) => {
    const account = mail.accounts.find(a => a.id === Number(id))
    return account ? [{ account, message }] : []
  }),
)

const syncingLabels = computed(() =>
  mail.accounts.filter(a => mail.syncing.has(a.id)).map(a => a.label),
)

async function loadDemo() {
  loadingDemo.value = true
  try {
    await mail.loadDemo()
  }
  finally {
    loadingDemo.value = false
  }
}
</script>

<template>
  <main class="min-w-0 flex-1 overflow-y-auto">
    <div
      v-if="mail.error"
      class="m-5 rounded-md bg-(--thoda-warn-bg) px-3 py-2 text-xs text-warning"
    >
      {{ mail.error }}
    </div>

    <div
      v-if="reader.error && !reader.thread"
      class="mx-5 mt-3 flex items-start gap-2 rounded-md bg-(--thoda-warn-bg) px-3 py-2 text-xs text-warning"
    >
      <UIcon
        name="i-lucide-circle-alert"
        class="mt-px size-3.5 shrink-0"
      />
      <span>{{ reader.error }}</span>
    </div>

    <div
      v-for="failure in failures"
      :key="failure.account.id"
      class="mx-5 mt-3 flex items-start gap-2 rounded-md bg-(--thoda-warn-bg) px-3 py-2 text-xs text-warning"
    >
      <UIcon
        name="i-lucide-circle-alert"
        class="mt-px size-3.5 shrink-0"
      />
      <span><strong>{{ failure.account.label }}</strong> ({{ failure.account.email }}) : {{ failure.message }}</span>
    </div>

    <template v-if="mail.rows.length">
      <section
        v-for="section in mail.sections ?? [{ key: 'all', label: null, rows: mail.rows }]"
        :key="section.key"
        :aria-label="section.label ?? undefined"
      >
        <h2
          v-if="section.label"
          class="sticky top-0 z-10 flex items-baseline gap-2 border-b border-muted bg-default/95 px-5 py-1.5 text-xs font-semibold text-muted backdrop-blur"
        >
          {{ section.label }}
          <span class="font-normal">{{ section.rows.length }}</span>
        </h2>
        <MailRow
          v-for="row in section.rows"
          :key="row.messageId ?? row.threadId"
          :row="row"
          :expanded="row.messageId === null && expanded === row.threadId"
          @toggle="expanded = expanded === row.threadId ? null : row.threadId"
        />
      </section>
      <p
        v-if="mail.periodApplies && mail.total > mail.rows.length"
        class="mx-5 my-6 text-center text-xs text-muted"
      >
        {{ t('list.period.truncated', { shown: number(mail.rows.length), total: number(mail.total) }) }}
      </p>
    </template>

    <div
      v-else-if="mail.ready && !mail.hasAccounts"
      class="mx-auto mt-24 flex max-w-sm flex-col items-center gap-3 text-center"
    >
      <UIcon
        name="i-lucide-inbox"
        class="size-8 text-muted"
      />
      <p class="text-base font-semibold">
        {{ t('list.empty.noAccountTitle') }}
      </p>
      <p class="text-muted">
        {{ t('list.empty.noAccountText') }}
      </p>
      <UButton
        :label="t('list.empty.addAccount')"
        icon="i-lucide-user-plus"
        @click="$emit('addAccount')"
      />
      <UButton
        :label="t('list.empty.demo')"
        color="neutral"
        variant="link"
        size="sm"
        :loading="loadingDemo"
        @click="loadDemo"
      />
    </div>

    <p
      v-else-if="mail.ready && syncingLabels.length"
      class="mx-5 my-16 flex items-center justify-center gap-2 text-center text-muted"
    >
      <UIcon
        name="i-lucide-loader-circle"
        class="size-4 animate-spin"
      />
      {{ t('list.empty.syncing', { accounts: syncingLabels.join(', ') }) }}
    </p>

    <p
      v-else-if="mail.ready && mail.periodApplies && mail.period.kind !== 'all' && mail.months.length"
      class="mx-5 my-16 text-center text-muted"
    >
      {{ t('list.empty.period') }}
    </p>

    <p
      v-else-if="mail.ready && mail.prefs.filter === 'unread'"
      class="mx-5 my-16 text-center text-muted"
    >
      {{ t('list.empty.unread') }}
    </p>

    <p
      v-else-if="mail.ready && mail.prefs.filter === 'drafts'"
      class="mx-5 my-16 text-center text-muted"
    >
      {{ t('list.empty.drafts') }}
    </p>

    <p
      v-else-if="mail.ready && mail.prefs.filter === 'sent'"
      class="mx-5 my-16 text-center text-muted"
    >
      {{ t('list.empty.sent') }}
    </p>

    <p
      v-else-if="mail.ready"
      class="mx-5 my-16 text-center text-muted"
    >
      {{ t('list.empty.all') }}
    </p>
  </main>
</template>
