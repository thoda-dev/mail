<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { Contact } from '~/bindings'

/** Carnet d'adresses : chercher, créer, modifier (nom, adresses), supprimer. Les gens à qui j'ai écrit sont proposés à la saisie sans y être. */
const open = defineModel<boolean>('open', { default: false })

const { t } = useI18n()
const contacts = useContactsStore()
const confirm = useConfirm()
const toast = useToast()
const query = ref('')
/** Contact en cours de modification ; `id` nul pour un nouveau. */
const editing = ref<{ id: number | null, name: string, emails: string[] } | null>(null)

watch(open, async (isOpen) => {
  if (!isOpen) {
    editing.value = null
    query.value = ''
    return
  }
  try {
    await contacts.load()
  }
  catch (e) {
    toast.add({ title: t('contacts.loadFailed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
}, { immediate: true })

const shown = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (!q) return contacts.list
  return contacts.list.filter(c => c.name.toLowerCase().includes(q) || c.emails.some(e => e.includes(q)))
})

function edit(contact: Contact | null) {
  editing.value = contact ? { id: contact.id, name: contact.name, emails: [...contact.emails] } : { id: null, name: '', emails: [] }
}

const invalid = computed(() => editing.value?.emails.filter(e => !looksLikeAddress(e)) ?? [])

async function save() {
  const draft = editing.value
  if (!draft || !draft.emails.length || invalid.value.length) return
  try {
    await contacts.save(draft.id, draft.name, draft.emails.map(emailOf))
    editing.value = null
  }
  catch (e) {
    toast.add({ title: t('contacts.saveFailed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
}

async function remove(contact: Contact) {
  const ok = await confirm({
    title: t('contacts.deleteTitle', { name: contact.name }),
    description: t('contacts.deleteDescription'),
    confirmLabel: t('common.delete'),
    color: 'error',
  })
  if (!ok) return
  try {
    await contacts.remove(contact.id)
  }
  catch (e) {
    toast.add({ title: t('contacts.deleteFailed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
  }
}
</script>

<template>
  <UModal
    v-model:open="open"
    :title="t('contacts.title')"
    :description="t('contacts.description')"
    :ui="{ content: 'sm:max-w-xl' }"
  >
    <template #body>
      <form
        v-if="editing"
        class="flex flex-col gap-3"
        @submit.prevent="save"
      >
        <UFormField :label="t('contacts.name')">
          <UInput
            v-model="editing.name"
            :placeholder="t('contacts.namePlaceholder')"
            class="w-full"
            autofocus
          />
        </UFormField>
        <UFormField
          :label="t('contacts.addresses')"
          :error="invalid.length ? t('contacts.invalid', { list: invalid.join(', ') }) : undefined"
        >
          <UInputTags
            v-model="editing.emails"
            :placeholder="t('contacts.addressesPlaceholder')"
            add-on-blur
            add-on-paste
            class="w-full"
          />
        </UFormField>
        <div class="flex justify-end gap-2">
          <UButton
            :label="t('common.cancel')"
            color="neutral"
            variant="ghost"
            @click="editing = null"
          />
          <UButton
            type="submit"
            :label="t('common.save')"
            :disabled="!editing.emails.length || invalid.length > 0"
          />
        </div>
      </form>

      <div
        v-else
        class="flex flex-col gap-3"
      >
        <div class="flex items-center gap-2">
          <UInput
            v-model="query"
            icon="i-lucide-search"
            :placeholder="t('contacts.search')"
            :aria-label="t('contacts.search')"
            class="min-w-0 flex-1"
          />
          <UButton
            :label="t('common.new')"
            icon="i-lucide-plus"
            color="neutral"
            variant="outline"
            @click="edit(null)"
          />
        </div>
        <p
          v-if="!shown.length"
          class="text-sm text-muted"
        >
          {{ contacts.list.length ? t('contacts.noMatch') : t('contacts.empty') }}
        </p>
        <ul
          v-else
          class="max-h-[420px] divide-y divide-default overflow-y-auto"
        >
          <li
            v-for="contact in shown"
            :key="contact.id"
            class="flex items-center gap-3 py-2"
          >
            <div class="selectable min-w-0 flex-1">
              <div class="truncate text-sm font-medium">
                {{ contact.name }}
              </div>
              <div class="truncate text-xs text-muted">
                {{ contact.emails.join(', ') }}
              </div>
            </div>
            <UButton
              icon="i-lucide-pencil"
              color="neutral"
              variant="ghost"
              size="sm"
              :aria-label="t('contacts.edit', { name: contact.name })"
              @click="edit(contact)"
            />
            <UButton
              icon="i-lucide-trash-2"
              color="neutral"
              variant="ghost"
              size="sm"
              :aria-label="t('contacts.delete', { name: contact.name })"
              @click="remove(contact)"
            />
          </li>
        </ul>
      </div>
    </template>
  </UModal>
</template>
