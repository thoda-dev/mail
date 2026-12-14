<script setup lang="ts">
import type { Attachment_Serialize } from '~/bindings'
import { commands } from '~/bindings'
import { useI18n } from 'vue-i18n'

/** Pièces jointes d'un message reçu : un clic l'ouvre, l'icône de téléchargement l'enregistre dans Téléchargements. */
const props = defineProps<{ messageId: number, attachments: Attachment_Serialize[] }>()

const { t } = useI18n()
const toast = useToast()
/** Pièce jointe en cours de téléchargement. */
const busy = ref<number | null>(null)

async function run(index: number, action: 'open' | 'save') {
  if (busy.value !== null) return
  busy.value = index
  try {
    if (action === 'open') {
      await commands.openAttachment(props.messageId, index)
    }
    else {
      const path = await commands.saveAttachment(props.messageId, index)
      toast.add({ title: t('reader.attachment.saved'), description: path.split(/[\\/]/).pop(), icon: 'i-lucide-download' })
    }
  }
  catch (e) {
    toast.add({ title: action === 'open' ? t('reader.attachment.openFailed') : t('reader.attachment.saveFailed'), description: String(e), color: 'error', icon: 'i-lucide-triangle-alert' })
  }
  finally {
    busy.value = null
  }
}
</script>

<template>
  <ul
    class="mt-3 flex flex-wrap gap-2"
    :aria-label="t('reader.attachment.list')"
  >
    <li
      v-for="a in attachments"
      :key="a.index"
      class="flex max-w-full items-center rounded-md border border-default bg-elevated text-xs"
    >
      <button
        type="button"
        class="flex min-w-0 items-center gap-2 py-1.5 pr-1 pl-2.5 hover:text-highlighted"
        :title="t('reader.attachment.open', { filename: a.filename })"
        @click="run(a.index, 'open')"
      >
        <UIcon
          :name="busy === a.index ? 'i-lucide-loader-circle' : attachmentIcon(a.mime, a.filename)"
          class="size-4 shrink-0 text-muted"
          :class="{ 'animate-spin': busy === a.index }"
        />
        <span class="truncate font-medium">{{ a.filename }}</span>
        <span class="shrink-0 text-muted">{{ formatSize(a.size) }}</span>
      </button>
      <UButton
        icon="i-lucide-download"
        color="neutral"
        variant="ghost"
        size="xs"
        :aria-label="t('reader.attachment.save', { filename: a.filename })"
        :title="t('reader.attachment.saveTitle')"
        class="mr-0.5"
        @click="run(a.index, 'save')"
      />
    </li>
  </ul>
</template>
