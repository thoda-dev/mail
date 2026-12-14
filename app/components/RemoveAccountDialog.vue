<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { Account_Serialize } from '~/bindings'

const open = defineModel<boolean>('open', { default: false })
const props = defineProps<{ account: Account_Serialize | null }>()

const { t } = useI18n()
const mail = useMailStore()
const toast = useToast()
const busy = ref(false)

async function confirm() {
  if (!props.account) return
  busy.value = true
  try {
    await mail.removeAccount(props.account.id)
    open.value = false
  }
  catch (e) {
    toast.add({ title: t('accounts.remove.failed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
  finally {
    busy.value = false
  }
}
</script>

<template>
  <UModal
    v-model:open="open"
    :title="account ? t('accounts.remove.title', { label: account.label }) : t('accounts.remove.titleNoAccount')"
    :ui="{ content: 'sm:max-w-md' }"
  >
    <template #body>
      <i18n-t
        v-if="account"
        keypath="accounts.remove.body"
        tag="p"
        class="text-sm"
      >
        <template #email>
          {{ account.email }}
        </template>
        <template #strong>
          <strong>{{ t('accounts.remove.bodyStrong') }}</strong>
        </template>
      </i18n-t>
    </template>
    <template #footer>
      <div class="flex w-full justify-end gap-2">
        <UButton
          :label="t('common.cancel')"
          color="neutral"
          variant="ghost"
          @click="open = false"
        />
        <UButton
          :label="t('accounts.remove.confirm')"
          color="error"
          :loading="busy"
          @click="confirm"
        />
      </div>
    </template>
  </UModal>
</template>
